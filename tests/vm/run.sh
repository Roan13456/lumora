#!/bin/bash
# Installs the Bazzite download in a Fedora virtual machine that imitates a
# Gigabyte G6 KF, reboots it and checks that the lighting still works.
#   tests/vm/run.sh lumora-*-bazzite-x86_64.tar.gz
# Needs qemu, KVM, iasl, cloud-localds and internet. Used by GitHub Actions.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
archive=$(realpath "$1")
fedora=${FEDORA:-45}
cd "$(mktemp -d)"
base="https://dl.fedoraproject.org/pub/fedora/linux/releases/$fedora/Cloud/x86_64/images"
image=$(curl -sfL "$base/" | grep -o 'Fedora-Cloud-Base-Generic[^"<>]*\.qcow2' | head -1)
curl -sfL -o disk.qcow2 "$base/$image"
qemu-img resize -q disk.qcow2 20G
iasl -p fake "$here/fake-clevo.dsl" >/dev/null
ssh-keygen -q -t ed25519 -N "" -f key
cat >user-data <<U
#cloud-config
users:
  - name: tester
    sudo: ALL=(ALL) NOPASSWD:ALL
    ssh_authorized_keys: ["$(cat key.pub)"]
U
echo "instance-id: t" >meta-data
cloud-localds seed.img user-data meta-data
qemu-system-x86_64 -enable-kvm -cpu host -M q35 -smp 4 -m 6G -display none -serial file:serial.log \
  -drive file=disk.qcow2,if=virtio -drive file=seed.img,if=virtio,format=raw \
  -nic user,model=virtio,hostfwd=tcp:127.0.0.1:2222-:22 \
  -acpitable file=fake.aml -smbios type=1,manufacturer=GIGABYTE,product="G6 KF" &
vm=$!
trap 'kill $vm 2>/dev/null || true' EXIT
o=(-i key -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR -o ConnectTimeout=5)
in_vm() { ssh "${o[@]}" -p 2222 tester@127.0.0.1 "$@"; }
wait_up() { for _ in $(seq 60); do in_vm true 2>/dev/null && return; sleep 3; done; tail -30 serial.log; return 1; }
wait_up
in_vm 'sudo dnf -y -q install "kernel-devel-$(uname -r)" "kernel-modules-$(uname -r)" podman python3-evdev audit systemd-container &&
  sudo loginctl enable-linger tester && ! command -v gcc'
scp -q "${o[@]}" -P 2222 "$archive" "$here/inside.sh" tester@127.0.0.1:
in_vm bash inside.sh setup
in_vm sudo systemctl reboot || true
sleep 8
wait_up
in_vm bash inside.sh after-reboot
