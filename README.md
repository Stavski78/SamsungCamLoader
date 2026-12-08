# SamsungCamLoader 1.0.0

A Windows x64 command-line utility for loading RAM firmware onto the **Samsung VG-STC5000** camera.

> **Compatibility notice:** SamsungCamLoader has been tested only with the Samsung VG-STC5000. Other Samsung camera models have not been tested and are not officially supported. Do not attempt to load this firmware onto other devices.

## What it does

When the camera is in bootloader mode (`VID:PID 04E8:2065`), `start`:

1. Detects the camera and verifies the firmware.
2. Requests administrator permission through Windows UAC if it is not already elevated.
3. Checks the WinUSB driver assigned to the camera's bootloader interface `MI_02`.
4. Installs WinUSB on `MI_02` if no driver is assigned.
5. Uploads the firmware to the camera's RAM after confirmation.
6. Waits for the camera to restart and appear as `04E8:2066`.

If the camera is already running (`04E8:2066`), `start` reports that it is ready and does not upload the firmware again.

The tool does **not** intentionally modify `MI_00` or `MI_01`.

![1](https://i.postimg.cc/L8QnS7tj/1.png)
(Program asking for proceed to load firmware.)

![2](https://i.postimg.cc/rwZKTb1r/2.png)
(Loading firmware into camera RAM.)

## Requirements

- Windows 10 or Windows 11, 64-bit.
- Samsung VG-STC5000 connected by USB.
- Administrator approval for driver installation when Windows requests it.

The prebuilt Windows executable does not require Rust to be installed. Rust and the Visual Studio C++ Build Tools are needed only when building from source.

## Download and run

This is a command-line application, not a graphical program. **Double-clicking the EXE is not the normal way to use it**: run it from PowerShell or Command Prompt so that you can see its output and enter the confirmation. (or use batch script included with exe file)

1. Extract the release archive to a folder.
2. Connect the VG-STC5000.
3. Open that folder in File Explorer.
4. Click the address bar, type `powershell`, and press Enter.
5. Run:

```powershell
.\samsungcamloader.exe start
```

When prompted, approve the Windows UAC request. Review the console output and type `y` to confirm the firmware upload.

To run without the interactive upload confirmation:

```powershell
.\samsungcamloader.exe start --yes
```

Use `--yes` only if you deliberately want to upload firmware automatically whenever the camera is detected in bootloader mode.

If PowerShell says that the command is not recognized, check that you are in the folder containing `samsungcamloader.exe`. You can list the files with:

```powershell
Get-ChildItem
```

## Command reference

Run commands from the directory containing `samsungcamloader.exe`.

| Command | Purpose |
|---|---|
| `.\samsungcamloader.exe --help` | Display general help and available commands. |
| `.\samsungcamloader.exe --version` | Display the program version. |
| `.\samsungcamloader.exe start` | Recommended automatic workflow: detect, verify, check/install WinUSB, upload after confirmation. |
| `.\samsungcamloader.exe start --yes` | Same workflow, but skips the interactive upload confirmation. |
| `.\samsungcamloader.exe list` | List Samsung USB devices visible to libusb and identify the VG-STC5000 state. |
| `.\samsungcamloader.exe inspect` | Display USB configuration, interface, alternate-setting, and endpoint descriptors. Does not change drivers or send firmware. |
| `.\samsungcamloader.exe probe` | Test whether libusb can open the detected camera. Does not send firmware. |
| `.\samsungcamloader.exe verify` | Verify the firmware embedded in the executable. Does not access the camera. |
| `.\samsungcamloader.exe verify "C:\Path\Heron_Ext_FW.bin"` | Verify an external firmware file. |
| `.\samsungcamloader.exe install-driver --confirm` | Check/install WinUSB on the exact bootloader interface `MI_02`. This command does not upload firmware. Run it from an elevated PowerShell if required. |
| `.\samsungcamloader.exe upload "C:\Path\Heron_Ext_FW.bin" --confirm` | Upload a verified external firmware file. Requires explicit confirmation; does not perform the automatic driver-installation workflow. |

### Useful diagnostic sequence

If the automatic `start` command does not work, collect diagnostic output with:

```powershell
.\samsungcamloader.exe --version
.\samsungcamloader.exe list
.\samsungcamloader.exe inspect
.\samsungcamloader.exe probe
.\samsungcamloader.exe verify
```

Do not repeatedly retry a failed firmware transfer without checking the camera state first.

## USB driver behavior and safety

In bootloader mode, the camera is a composite USB device. SamsungCamLoader targets only:

- Vendor ID: `04E8`
- Product ID: `2065`
- Interface: `MI_02`

The other bootloader interfaces are intentionally left alone:

- `MI_00` — USB Video Class control interface.
- `MI_01` — USB Video Class streaming interface.

The application will not intentionally install a driver on the parent USB device or on a different interface. If WinUSB is already assigned to `MI_02`, no driver change is needed. If another driver is already assigned there, the automatic workflow stops rather than replacing it.

Windows may display a UAC prompt and driver-installation/security prompts. Approve them only if you trust the executable and intend to use it with this camera. Do not disable Windows driver-signature enforcement.

## Firmware information and source

The firmware file used by this project is:

- File: `Heron_Ext_FW.bin`
- Original public repository: [ondrej-zary/samsung-tvcam-fwloader](https://github.com/ondrej-zary/samsung-tvcam-fwloader)
- Upstream file: [Heron_Ext_FW.bin](https://github.com/ondrej-zary/samsung-tvcam-fwloader/blob/master/Heron_Ext_FW.bin)
- Expected size: `724,644` bytes
- SHA-256: `6d4419d7d055ae8db5e669d1a12c52cd762ba76c3069a753a1c08070f8a76c3c`

The upstream repository identifies `Heron_Ext_FW.bin` as the firmware for the Samsung VG-STC5000 (`04e8:2065`). This project obtains the firmware file from that public repository. This attribution identifies the source from which the file was obtained; it does **not** claim that Ondrej Zary authored the firmware or establish separate permission to redistribute it.

The firmware is embedded into `samsungcamloader.exe` at build time and is checked by size and SHA-256 before upload. It is loaded into the camera's RAM, so it may need to be uploaded again after the camera loses power.

**Redistribution notice:** the GPL license for the loader source code does not automatically grant redistribution rights for the firmware binary. Before publishing or distributing an executable containing `Heron_Ext_FW.bin`, verify that you have permission to redistribute the firmware. The fact that the file is publicly available in the upstream repository is not, by itself, proof of such permission.

## AIT transfer behavior

The implementation follows the AIT USB control-transfer sequence used by the upstream reference loader:

- USB control transfers through endpoint zero.
- 32-byte data packets.
- 3000 ms transfer timeout.
- 1 ms delay between successfully sent data packets.
- No automatic retry after an ambiguous transfer failure.

The application does not retry a failed data packet because it cannot determine whether the camera processed that packet before the host reported an error. On failure, it stops and reports the packet number.

## Building from source

### Build on Windows

Install the stable Rust toolchain and the Visual Studio Build Tools with the C++ workload. Open PowerShell in the project directory and run:

```powershell
rustup default stable
cargo build --release
```

The executable will be created at:

```text
target\release\samsungcamloader.exe
```

### Explicit Windows x64 MSVC build

```powershell
rustup target add x86_64-pc-windows-msvc
cargo build --release --target x86_64-pc-windows-msvc
```

The executable will be created at:

```text
target\x86_64-pc-windows-msvc\release\samsungcamloader.exe
```

The firmware is embedded with Rust's `include_bytes!` macro during compilation. A prebuilt executable does not need a separate firmware directory.

## Troubleshooting

**The EXE opens and immediately closes**

This is a console application, not a GUI. Open PowerShell in the executable's folder and run `.\samsungcamloader.exe start`. Do not launch it by double-clicking if you need to interact with it or read error messages.

**The program says the camera was not detected**

Reconnect the camera and run `list`. Confirm that Windows detects it and that it appears as `04E8:2065` (bootloader) or `04E8:2066` (firmware running).

**The camera is detected, but libusb cannot open it**

In bootloader mode, WinUSB must be assigned to `MI_02`. Do not change the drivers for `MI_00` or `MI_01`, because doing so may break Windows UVC video functionality.

**The program reports that another driver is already assigned to MI_02**

The automatic workflow intentionally does not replace an unexpected driver. Inspect the interface's driver assignment in Windows before making any change.

**A firmware transfer fails**

Do not repeatedly restart uploads. Check the reported error and camera state first. If the camera appears as `04E8:2066`, the firmware is already running and another upload is unnecessary.

## Project background and attribution

The AIT protocol implementation and command-sequence reference are based on [samsung-tvcam-fwloader by Ondrej Zary](https://github.com/ondrej-zary/samsung-tvcam-fwloader), which is licensed under GPL-3.0. See the included `LICENSE` file for the applicable source-code license.

## Disclaimer

SamsungCamLoader is an unofficial community tool. It is not affiliated with, endorsed by, or supported by Samsung. Use it at your own risk. No warranty is provided. Verify that the connected device is the intended VG-STC5000 before uploading firmware.
