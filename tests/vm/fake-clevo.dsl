// Imitates the lighting part of a three-zone Clevo keyboard's firmware.
DefinitionBlock ("", "SSDT", 2, "LUMORA", "FAKECLV", 1) {
  Scope (\_SB) { Device (CLVO) {
    Name (_HID, "CLV0001")
    Method (_DSM, 4, Serialized) {
      If (LEqual (Arg0, ToUUID ("93f224e4-fbdc-4bbf-add6-db71bdc0afad"))) {
        If (LEqual (ToInteger (Arg2), 0x0D)) {
          Name (BUF, Buffer (0x20) {})
          BUF [0x0F] = 2
          Return (BUF)
        }
        Return (Zero)
      }
      Return (Buffer (1) { 0 })
    }
  } }
}
