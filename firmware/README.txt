# Firmware asset

`Heron_Ext_FW.bin` is obtained from the public upstream repository:

- Repository: https://github.com/ondrej-zary/samsung-tvcam-fwloader
- File: https://github.com/ondrej-zary/samsung-tvcam-fwloader/blob/master/Heron_Ext_FW.bin

The upstream README identifies this file as the firmware for the Samsung VG-STC5000 (`04e8:2065`). This records the source from which the file was obtained; it does not establish who authored the firmware or grant separate redistribution permission.

The file is embedded into `SamsungCamLoader.exe` at build time using Rust's `include_bytes!` macro.

Expected file size: `724644` bytes

Expected SHA-256:
`6d4419d7d055ae8db5e669d1a12c52cd762ba76c3069a753a1c08070f8a76c3c`

The application verifies both values before uploading the firmware.

**Redistribution notice:** firmware redistribution rights are separate from the source-code license. Do not publish this binary or an executable containing it unless you have permission to redistribute it. Public availability in the upstream repository is not, by itself, proof of redistribution permission.
