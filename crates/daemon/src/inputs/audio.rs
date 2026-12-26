//! Sound level per frequency band of whatever the computer is playing.
//! Only the output is captured, never the microphone, and nothing is stored.
use super::{Event, StopFn};
use lumora_core::effects::BANDS;
use std::f32::consts::PI;
use std::sync::mpsc::Sender;

const RATE: u32 = 22_050;
const N: usize = 1024;
/// Samples per update: 30 updates per second.
const HOP: usize = RATE as usize / 30;

struct Analyzer {
    window: Vec<f32>,
    ring: Vec<f32>,
    pending: usize,
    bands: [f32; BANDS],
    peak: f32,
    sent: [f32; BANDS],
}

impl Analyzer {
    fn new() -> Self {
        let window = (0..N).map(|i| 0.5 - 0.5 * (2.0 * PI * i as f32 / N as f32).cos()).collect();
        Analyzer { window, ring: vec![0.0; N], pending: 0, bands: [0.0; BANDS], peak: 0.02, sent: [0.0; BANDS] }
    }

    /// Adds samples; returns bands when there is something new to show.
    fn push(&mut self, samples: impl Iterator<Item = f32>) -> Option<[f32; BANDS]> {
        let before = self.pending;
        self.ring.extend(samples);
        self.pending += self.ring.len() - N;
        self.ring.drain(..self.ring.len() - N);
        debug_assert!(self.pending >= before);
        if self.pending < HOP {
            return None;
        }
        self.pending = 0;
        let mut re: Vec<f32> = self.ring.iter().zip(&self.window).map(|(a, b)| a * b).collect();
        let mut im = vec![0.0; N];
        fft(&mut re, &mut im);
        let hz = |b: f32| 40.0 * 250f32.powf(b / BANDS as f32); // 40 Hz .. 10 kHz
        let mut raw = [0f32; BANDS];
        for (b, v) in raw.iter_mut().enumerate() {
            let bin = |f: f32| (f * N as f32 / RATE as f32) as usize;
            let lo = bin(hz(b as f32)).max(1);
            let hi = bin(hz(b as f32 + 1.0)).max(lo + 1).min(N / 2);
            let max = (lo..hi).map(|i| re[i].hypot(im[i])).fold(0.0, f32::max) / (N as f32 / 4.0);
            *v = max * (1.0 + b as f32 * 0.25); // treble carries less energy
        }
        // Follow the volume slowly, so quiet music still fills the range.
        let loudest = raw.iter().copied().fold(0.0, f32::max);
        self.peak = (self.peak * 0.995).max(loudest).max(0.01);
        for (out, v) in self.bands.iter_mut().zip(raw) {
            let v = if loudest < 0.0015 { 0.0 } else { (v / self.peak).sqrt() };
            *out = v.max(*out * 0.86); // fast rise, slow fall
            if *out < 0.01 {
                *out = 0.0;
            }
        }
        let changed = self.bands.iter().zip(self.sent).any(|(a, b)| (a - b).abs() > 0.01) || self.bands != self.sent && self.bands == [0.0; BANDS];
        changed.then(|| {
            self.sent = self.bands;
            self.bands
        })
    }
}

/// In-place radix-2 FFT.
fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let bits = n.trailing_zeros();
    for i in 0..n {
        let j = i.reverse_bits() >> (usize::BITS - bits);
        if j > i {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let (wi, wr) = (-2.0 * PI / len as f32).sin_cos();
        for start in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0, 0.0);
            for a in start..start + len / 2 {
                let b = a + len / 2;
                let (tr, ti) = (re[b] * cr - im[b] * ci, re[b] * ci + im[b] * cr);
                (re[b], im[b]) = (re[a] - tr, im[a] - ti);
                (re[a], im[a]) = (re[a] + tr, im[a] + ti);
                (cr, ci) = (cr * wr - ci * wi, cr * wi + ci * wr);
            }
        }
        len *= 2;
    }
}

/// `parec` ships with PulseAudio's tools and works with PipeWire on all three
/// supported distributions, so no audio library has to be loaded.
#[cfg(unix)]
pub fn start(tx: Sender<Event>) -> Result<StopFn, String> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    let mut child = Command::new("parec")
        .args(["--device=@DEFAULT_MONITOR@", "--format=s16le", "--channels=1", "--latency-msec=30", "--raw"])
        .args(["--client-name=Lumora", &format!("--rate={RATE}")])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "the music mode needs 'parec' (package pulseaudio-utils, on Arch libpulse)")?;
    let mut out = child.stdout.take().ok_or("no output from parec")?;
    std::thread::spawn(move || {
        let mut an = Analyzer::new();
        let mut buf = [0u8; HOP * 2];
        while out.read_exact(&mut buf).is_ok() {
            let samples = buf.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0);
            if let Some(b) = an.push(samples)
                && tx.send(Event::Bands(b)).is_err()
            {
                return;
            }
        }
        let _ = tx.send(Event::Bands([0.0; BANDS]));
    });
    Ok(Box::new(move || {
        let _ = child.kill();
        let _ = child.wait();
    }))
}

/// WASAPI loopback of the default output.
#[cfg(windows)]
pub fn start(tx: Sender<Event>) -> Result<StopFn, String> {
    use std::time::Duration;
    use windows::Win32::Media::Audio::*;
    use windows::Win32::System::Com::*;
    super::spawn(move |stop| {
        let run = || -> windows::core::Result<()> {
            unsafe {
                CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
                let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
                let device = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
                let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
                let format = WAVEFORMATEX {
                    wFormatTag: WAVE_FORMAT_PCM as u16,
                    nChannels: 1,
                    nSamplesPerSec: RATE,
                    nAvgBytesPerSec: RATE * 2,
                    nBlockAlign: 2,
                    wBitsPerSample: 16,
                    cbSize: 0,
                };
                let flags = AUDCLNT_STREAMFLAGS_LOOPBACK
                    | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                    | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
                client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 2_000_000, 0, &format, None)?;
                let capture: IAudioCaptureClient = client.GetService()?;
                client.Start()?;
                let mut an = Analyzer::new();
                while !stop.wait(Duration::from_millis(33)) {
                    let mut latest = None;
                    let mut frames_seen = 0;
                    while capture.GetNextPacketSize()? > 0 {
                        let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
                        capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                        let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
                        let pcm = data as *const i16;
                        let samples = (0..frames as usize).map(|i| if silent { 0.0 } else { pcm.add(i).read_unaligned() as f32 / 32768.0 });
                        latest = an.push(samples).or(latest);
                        frames_seen += frames;
                        capture.ReleaseBuffer(frames)?;
                    }
                    if frames_seen == 0 {
                        // Loopback delivers nothing while nothing plays.
                        latest = an.push(std::iter::repeat_n(0.0, HOP));
                    }
                    if let Some(b) = latest
                        && tx.send(Event::Bands(b)).is_err()
                    {
                        break;
                    }
                }
                client.Stop()
            }
        };
        if let Err(e) = run() {
            let _ = tx.send(Event::InputFailed("audio", format!("cannot listen to the sound output: {e}")));
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tone(hz: f32) -> [f32; BANDS] {
        let mut a = Analyzer::new();
        let mut last = [0.0; BANDS];
        for n in 0..20 {
            let s = (0..HOP).map(|i| ((n * HOP + i) as f32 * 2.0 * PI * hz / RATE as f32).sin() * 0.3);
            last = a.push(s).unwrap_or(last);
        }
        last
    }
    #[test]
    fn tones_land_in_the_right_band() {
        let peak = |b: [f32; BANDS]| (0..BANDS).max_by(|x, y| b[*x].total_cmp(&b[*y])).unwrap();
        let (low, mid, high) = (peak(tone(80.0)), peak(tone(1000.0)), peak(tone(8000.0)));
        assert!(low < 4 && (7..12).contains(&mid) && high > 13, "{low} {mid} {high}");
    }
    #[test]
    fn silence_goes_quiet() {
        let mut a = Analyzer::new();
        a.push((0..HOP).map(|i| (i as f32 * 0.3).sin()));
        let sent = (0..200).filter(|_| a.push(std::iter::repeat_n(0.0, HOP)).is_some()).count();
        assert!(sent < 60 && a.push(std::iter::repeat_n(0.0, HOP)).is_none());
        assert_eq!(a.sent, [0.0; BANDS]);
    }
}
