// SamsungCamLoader - firmware loader for Samsung VG-STC5000.
// Copyright (C) 2026 SamsungCamLoader contributors.
//
// The AIT USB command sequence and firmware metadata are based on the
// samsung-tvcam-fwloader project by Ondrej Zary (GPL-3.0).
// The verified firmware binary is embedded into the executable at build time.

use anyhow::{anyhow, bail, Context as AnyhowContext, Result};
use clap::{Parser, Subcommand};
use rusb::{Context, Device, DeviceHandle, UsbContext};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::thread::sleep;
use std::time::{Duration, Instant};

#[cfg(windows)]
use wdi_rs::{create_list, CreateListOptions, DriverInstaller, DriverType};

const USB_VID: u16 = 0x04E8;
const USB_PID_BOOTLOADER: u16 = 0x2065;
const USB_PID_FIRMWARE: u16 = 0x2066;

// Values copied from the original AIT implementation:
// bmRequestType = CLASS | DEVICE | OUT = 0x20
// bRequest      = 0x01
// wIndex        = 0x0600
// wValue        = command << 8
const AIT_REQUEST_TYPE: u8 = 0x20;
const AIT_REQUEST: u8 = 0x01;
const AIT_INDEX: u16 = 0x0600;
const AIT_CMD_UPLOAD: u16 = 0x0300;
const AIT_CMD_FIRMWARE: u16 = 0x0400;
const AIT_CHUNK_SIZE: usize = 32;
const USB_TIMEOUT: Duration = Duration::from_millis(3000);
// Small pacing gap between successful AIT data packets to reduce sustained USB pressure.
const AIT_PACKET_DELAY: Duration = Duration::from_millis(1);

const EMBEDDED_FIRMWARE: &[u8] = include_bytes!("../firmware/Heron_Ext_FW.bin");
const EXPECTED_FIRMWARE_SIZE: usize = 724_644;
const EXPECTED_FIRMWARE_SHA256: &str =
    "6d4419d7d055ae8db5e669d1a12c52cd762ba76c3069a753a1c08070f8a76c3c";

#[derive(Parser, Debug)]
#[command(name = "SamsungCamLoader", version, about = "Samsung VG-STC5000 firmware loader")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// List Samsung USB devices visible to libusb.
    List,
    /// Show USB configuration and interface descriptors for VG-STC5000.
    Inspect,
    /// Open the camera through libusb without sending USB control transfers.
    Probe,
    /// Verify the firmware file size and SHA-256 without touching the camera.
    Verify {
        /// Optional external firmware file. If omitted, verifies the firmware embedded in the executable.
        #[arg(value_name = "FIRMWARE")]
        firmware: Option<PathBuf>,
    },
    /// Upload firmware to VG-STC5000 RAM. Requires explicit --confirm.
    Upload {
        #[arg(value_name = "FIRMWARE")]
        firmware: PathBuf,
        /// Confirm that the firmware will be uploaded to the connected camera.
        #[arg(long)]
        confirm: bool,
    },
    /// Install WinUSB only on the VG-STC5000 bootloader interface MI_02.
    InstallDriver {
        /// Confirm installation of WinUSB on the exact MI_02 interface.
        #[arg(long)]
        confirm: bool,
    },
    /// Start the camera: detect its state, upload only in bootloader mode, then wait for firmware.
    Start {
        /// Optional external firmware path. By default, uses the verified firmware embedded in the executable.
        #[arg(value_name = "FIRMWARE")]
        firmware: Option<PathBuf>,
        /// Skip the interactive upload confirmation.
        #[arg(long)]
        yes: bool,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Commands::List => list_devices(),
        Commands::Inspect => inspect_camera(),
        Commands::Probe => probe_camera(),
        Commands::Verify { firmware } => match firmware {
            Some(path) => verify_firmware(&path).map(|_| ()),
            None => verify_firmware_data(EMBEDDED_FIRMWARE.to_vec(), "embedded firmware").map(|_| ()),
        },
        Commands::Upload { firmware, confirm } => upload_firmware(&firmware, confirm),
        Commands::InstallDriver { confirm } => install_bootloader_driver(confirm),
        Commands::Start { firmware, yes } => start_camera(firmware, yes),
    }
}

#[cfg(windows)]
fn install_bootloader_driver(confirmed: bool) -> Result<()> {
    if !confirmed {
        bail!("Driver installation requires explicit confirmation. Run again with --confirm.");
    }
    ensure_bootloader_driver()
}

#[cfg(windows)]
fn ensure_bootloader_driver() -> Result<()> {
    println!("Checking the driver for the exact VG-STC5000 interface MI_02 (04E8:2065)...");
    println!("MI_00 and MI_01 will not be modified.");

    let devices = create_list(CreateListOptions {
        list_all: true,
        list_hubs: false,
        trim_whitespaces: true,
    })
    .map_err(|e| anyhow!("Failed to enumerate devices through libwdi: {e}"))?;

    let matches: Vec<_> = devices.iter().filter(|d| {
        d.vid == USB_VID && d.pid == USB_PID_BOOTLOADER && d.mi == 2
    }).collect();

    let target = match matches.len() {
        0 => bail!("The exact VG-STC5000 interface MI_02 (04E8:2065) was not found. No driver will be installed on the parent device or another interface."),
        1 => matches.into_iter().next().unwrap(),
        count => bail!("Found {count} matching MI_02 interfaces. Disconnect other cameras and try again."),
    };

    println!("  VID:PID : {:04X}:{:04X}", target.vid, target.pid);
    println!("  MI      : {:02}", target.mi);
    println!("  Description: {}", target.desc.as_deref().unwrap_or("not available"));
    println!("  Driver: {}", target.driver.as_deref().unwrap_or("not available"));

    if let Some(driver) = target.driver.as_deref() {
        if driver.to_ascii_lowercase().contains("winusb") {
            println!("WinUSB is already assigned to MI_02.");
            return Ok(());
        }
        bail!("MI_02 already has the '{driver}' driver assigned. It will not be replaced automatically.");
    }

    println!("WinUSB is not installed. Installing it on MI_02 only...");
    let installed = DriverInstaller::for_specific_device(target)
        .with_driver_type(DriverType::WinUsb)
        .install()
        .map_err(|e| anyhow!("libwdi failed to install WinUSB: {e}"))?;
    println!("WinUSB installed for {:04X}:{:04X}, MI_{:02}.", installed.vid, installed.pid, installed.mi);
    Ok(())
}

#[cfg(not(windows))]
fn install_bootloader_driver(_confirmed: bool) -> Result<()> {
    bail!("WinUSB installation is available only in Windows x64 builds.")
}

fn new_context() -> Result<Context> {
    Context::new().context("Failed to initialize libusb")
}

fn list_devices() -> Result<()> {
    let context = new_context()?;
    let devices = context.devices().context("Failed to retrieve the USB device list")?;
    let mut samsung_count = 0usize;
    let mut camera_found = false;

    println!("SamsungCamLoader {}", env!("CARGO_PKG_VERSION"));
    println!("Samsung USB devices (VID 04E8):\n");

    for device in devices.iter() {
        let descriptor = match device.device_descriptor() {
            Ok(value) => value,
            Err(error) => {
                eprintln!("Failed to read device descriptor: {error}");
                continue;
            }
        };
        if descriptor.vendor_id() != USB_VID {
            continue;
        }
        samsung_count += 1;
        let pid = descriptor.product_id();
        let state = match pid {
            USB_PID_BOOTLOADER => {
                camera_found = true;
                "  <-- VG-STC5000 (bootloader)"
            }
            USB_PID_FIRMWARE => {
                camera_found = true;
                "  <-- VG-STC5000 (firmware running)"
            }
            _ => "",
        };
        println!(
            "VID:PID {:04X}:{:04X} | bus {} | address {}{}",
            descriptor.vendor_id(),
            pid,
            device.bus_number(),
            device.address(),
            state
        );
    }

    if samsung_count == 0 {
        println!("No Samsung devices found.");
    }
    if camera_found {
        println!("\nVG-STC5000 detected.");
    } else {
        println!("\nVG-STC5000 not detected (04E8:2065 or 04E8:2066). Check the cable and USB connection.");
    }
    println!("\nPID 2065 indicates bootloader mode; PID 2066 indicates that the firmware is running.");
    Ok(())
}

fn find_camera(context: &Context) -> Result<Device<Context>> {
    let devices = context.devices().context("Failed to retrieve the USB device list")?;
    let mut matches = Vec::new();
    for device in devices.iter() {
        let descriptor = device.device_descriptor()?;
        if descriptor.vendor_id() == USB_VID
            && (descriptor.product_id() == USB_PID_BOOTLOADER
                || descriptor.product_id() == USB_PID_FIRMWARE)
        {
            matches.push(device);
        }
    }
    match matches.len() {
        0 => bail!("VG-STC5000 not found (USB VID:PID 04E8:2065 or 04E8:2066)."),
        1 => Ok(matches.remove(0)),
        count => bail!("Found {count} VG-STC5000 devices. Leave only one camera connected."),
    }
}

fn find_bootloader_camera(context: &Context) -> Result<Device<Context>> {
    let devices = context.devices().context("Failed to retrieve the USB device list")?;
    let mut matches = Vec::new();
    for device in devices.iter() {
        let descriptor = device.device_descriptor()?;
        if descriptor.vendor_id() == USB_VID
            && descriptor.product_id() == USB_PID_BOOTLOADER
        {
            matches.push(device);
        }
    }
    match matches.len() {
        0 => bail!("No camera found in bootloader mode (04E8:2065). If the list command shows 04E8:2066, the firmware is already running and no upload is needed."),
        1 => Ok(matches.remove(0)),
        count => bail!("Found {count} devices with VID:PID 04E8:2065. Leave only one camera connected."),
    }
}

fn probe_camera() -> Result<()> {
    let context = new_context()?;
    let device = find_camera(&context)?;
    let descriptor = device.device_descriptor()?;

    println!("Samsung VG-STC5000 - safe USB access test");
    println!("VID:PID : {:04X}:{:04X}", descriptor.vendor_id(), descriptor.product_id());
    if descriptor.product_id() == USB_PID_FIRMWARE {
        println!("Status: firmware running (04E8:2066).");
        println!("libusb open test skipped: Windows handles the camera as a class device.");
        println!("The UVC/Audio interfaces are handled by Windows; lack of libusb access does not indicate a failure.");
        return Ok(());
    }

    println!("Status: bootloader (04E8:2065).");
    println!("Attempting to open a libusb device handle (without claim_interface or transfers)...");

    match device.open() {
        Ok(handle) => {
            println!("RESULT: libusb opened the device.");
            println!("No USB requests or firmware data were sent.");
            drop(handle);
            Ok(())
        }
        Err(error) => {
            println!("RESULT: failed to open the device through libusb: {error}");
            println!("No drivers were changed and no transfers were sent.");
            println!("This does not mean the camera is damaged; Windows may require a suitable driver for the USB interface.");
            Err(anyhow!("libusb open test failed: {error}"))
        }
    }
}

fn inspect_camera() -> Result<()> {
    let context = new_context()?;
    let device = find_camera(&context)?;
    let descriptor = device.device_descriptor()?;

    println!("Samsung VG-STC5000 - USB diagnostics");
    println!("VID:PID       : {:04X}:{:04X}", descriptor.vendor_id(), descriptor.product_id());
    match descriptor.product_id() {
        USB_PID_BOOTLOADER => println!("Status        : bootloader (firmware is not running)"),
        USB_PID_FIRMWARE => println!("Status        : firmware running"),
        _ => unreachable!(),
    }
    println!("USB revision  : {:?}", descriptor.usb_version());
    println!("Device class  : {:02X}", descriptor.class_code());
    println!("Configurations: {}", descriptor.num_configurations());

    for config_index in 0..descriptor.num_configurations() {
        let config = device.config_descriptor(config_index)?;
        println!("\nConfiguration {} (value {})", config_index, config.number());
        for interface in config.interfaces() {
            for alt in interface.descriptors() {
                println!(
                    "  MI_{:02} alt {} | class {:02X} subclass {:02X} protocol {:02X}",
                    alt.interface_number(),
                    alt.setting_number(),
                    alt.class_code(),
                    alt.sub_class_code(),
                    alt.protocol_code()
                );
                for endpoint in alt.endpoint_descriptors() {
                    println!(
                        "    endpoint 0x{:02X} | {:?} | max packet {}",
                        endpoint.address(),
                        endpoint.transfer_type(),
                        endpoint.max_packet_size()
                    );
                }
            }
        }
    }

    println!("\nNo drivers were changed and no write requests were sent.");
    Ok(())
}

fn find_camera_pid(context: &Context) -> Result<Option<u16>> {
    let devices = context.devices().context("Failed to retrieve the USB device list")?;
    let mut found = Vec::new();
    for device in devices.iter() {
        let descriptor = device.device_descriptor()?;
        if descriptor.vendor_id() == USB_VID
            && (descriptor.product_id() == USB_PID_BOOTLOADER
                || descriptor.product_id() == USB_PID_FIRMWARE)
        {
            found.push(descriptor.product_id());
        }
    }
    match found.len() {
        0 => Ok(None),
        1 => Ok(found.first().copied()),
        count => bail!("Found {count} VG-STC5000 devices. Connect only one camera."),
    }
}

fn wait_for_firmware(context: &Context, timeout: Duration) -> Result<bool> {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if find_camera_pid(context)? == Some(USB_PID_FIRMWARE) {
            return Ok(true);
        }
        sleep(Duration::from_millis(500));
    }
    Ok(false)
}

fn start_camera(firmware_arg: Option<PathBuf>, skip_confirmation: bool) -> Result<()> {
    let context = new_context()?;
    match find_camera_pid(&context)? {
        Some(USB_PID_FIRMWARE) => {
            println!("VG-STC5000 is already running (04E8:2066). Firmware will not be uploaded again.");
            println!("The camera is ready to use in Windows.");
            return Ok(());
        }
        Some(USB_PID_BOOTLOADER) => println!("VG-STC5000 detected in bootloader mode (04E8:2065)."),
        None => bail!("VG-STC5000 not detected. Connect the camera and try again."),
        Some(_) => unreachable!(),
    }

    // Verify the firmware before requesting elevation or changing a driver.
    let firmware = match firmware_arg.as_ref() {
        Some(path) => load_and_verify_firmware(path)?,
        None => {
            println!("\nFirmware: embedded in SamsungCamLoader.exe");
            verify_firmware_data(EMBEDDED_FIRMWARE.to_vec(), "embedded firmware")?
        }
    };

    #[cfg(windows)]
    {
        if !is_elevated() {
            println!("Driver installation requires administrator privileges. Displaying the UAC prompt...");
            let absolute_firmware = firmware_arg.as_ref().map(|path| {
                if path.is_absolute() { path.clone() }
                else { std::env::current_dir().unwrap_or_default().join(path) }
            });
            relaunch_elevated(absolute_firmware.as_deref(), skip_confirmation)?;
            return Ok(());
        }
        ensure_bootloader_driver()?;
        wait_for_libusb_access(Duration::from_secs(20))?;
    }

    #[cfg(not(windows))]
    bail!("Automatic WinUSB installation is available only on Windows.");

    if !skip_confirmation {
        println!("\nThe camera is in bootloader mode. Firmware will be uploaded to RAM.");
        print!("Continue? [y/N]: ");
        use std::io::{self, Write};
        io::stdout().flush().ok();
        let mut answer = String::new();
        io::stdin().read_line(&mut answer).context("Failed to read confirmation")?;
        if !matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
            println!("Cancelled. No firmware was uploaded.");
            return Ok(());
        }
    }

    upload_firmware_data(firmware)
}

#[cfg(windows)]
fn wait_for_libusb_access(timeout: Duration) -> Result<()> {
    println!("Waiting for WinUSB/libusb access...");
    let started = Instant::now();
    let mut last_error = String::new();
    while started.elapsed() < timeout {
        let context = new_context()?;
        match find_bootloader_camera(&context).and_then(|device| {
            device.open().map(|handle| { drop(handle); () })
                .map_err(|e| anyhow!("libusb: {e}"))
        }) {
            Ok(()) => {
                println!("Camera access through libusb: OK.");
                return Ok(());
            }
            Err(error) => last_error = error.to_string(),
        }
        sleep(Duration::from_millis(500));
    }
    bail!("Could not access the camera through libusb within {} seconds. Last error: {}. Try disconnecting and reconnecting the camera.", timeout.as_secs(), last_error)
}

#[cfg(windows)]
fn is_elevated() -> bool {
    unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() != 0 }
}

#[cfg(windows)]
fn relaunch_elevated(firmware: Option<&std::path::Path>, skip_confirmation: bool) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    let exe = std::env::current_exe().context("Failed to determine the executable path")?;
    let mut args = String::from("start");
    if let Some(path) = firmware {
        args.push(' ');
        args.push_str(&quote_windows_arg(&path.to_string_lossy()));
    }
    if skip_confirmation { args.push_str(" --yes"); }
    let exe_w: Vec<u16> = exe.as_os_str().encode_wide().chain(Some(0)).collect();
    let verb_w: Vec<u16> = "runas".encode_utf16().chain(Some(0)).collect();
    let args_w: Vec<u16> = args.encode_utf16().chain(Some(0)).collect();
    let result = unsafe {
        windows_sys::Win32::UI::Shell::ShellExecuteW(
            std::ptr::null_mut(), verb_w.as_ptr(), exe_w.as_ptr(), args_w.as_ptr(),
            std::ptr::null(), windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
        )
    };
    if (result as isize) <= 32 {
        bail!("Failed to relaunch the application with administrator privileges (ShellExecuteW: {}).", result as isize);
    }
    println!("An elevated instance has been launched. The operation will continue in the new window.");
    Ok(())
}

#[cfg(windows)]
fn quote_windows_arg(value: &str) -> String {
    if !value.is_empty() && !value.chars().any(|c| c.is_whitespace() || c == '"') {
        return value.to_string();
    }
    let mut out = String::from("\"");
    let mut slashes = 0usize;
    for ch in value.chars() {
        if ch == '\\' { slashes += 1; }
        else if ch == '"' {
            out.push_str(&"\\".repeat(slashes * 2 + 1));
            out.push('"');
            slashes = 0;
        } else {
            out.push_str(&"\\".repeat(slashes));
            out.push(ch);
            slashes = 0;
        }
    }
    out.push_str(&"\\".repeat(slashes * 2));
    out.push('"');
    out
}

fn load_and_verify_firmware(path: &PathBuf) -> Result<Vec<u8>> {
    let data = std::fs::read(path)
        .with_context(|| format!("Failed to read firmware: {}", path.display()))?;
    verify_firmware_data(data, &path.display().to_string())
}

fn verify_firmware_data(data: Vec<u8>, label: &str) -> Result<Vec<u8>> {
    let digest = Sha256::digest(&data);
    let actual_hash = hex::encode(digest);

    println!("Firmware : {label}");
    println!("Size     : {} bytes", data.len());
    println!("SHA-256  : {actual_hash}");

    if data.len() != EXPECTED_FIRMWARE_SIZE {
        bail!("Invalid firmware size. Expected {} bytes.", EXPECTED_FIRMWARE_SIZE);
    }
    if actual_hash != EXPECTED_FIRMWARE_SHA256 {
        bail!("SHA-256 does not match the expected Heron_Ext_FW.bin. Aborting.");
    }
    println!("Firmware verification: OK");
    Ok(data)
}

fn verify_firmware(path: &PathBuf) -> Result<Vec<u8>> {
    load_and_verify_firmware(path)
}

fn send_ait_control(
    handle: &DeviceHandle<Context>,
    value: u16,
    payload: &[u8],
) -> Result<()> {
    let transferred = handle
        .write_control(
            AIT_REQUEST_TYPE,
            AIT_REQUEST,
            value,
            AIT_INDEX,
            payload,
            USB_TIMEOUT,
        )
        .with_context(|| {
            format!(
                "USB control transfer failed (bmRequestType=0x{AIT_REQUEST_TYPE:02X}, bRequest=0x{AIT_REQUEST:02X}, wValue=0x{value:04X}, wIndex=0x{AIT_INDEX:04X})"
            )
        })?;

    if transferred != payload.len() {
        bail!("Incomplete USB control transfer: sent {transferred}/{} bytes", payload.len());
    }
    Ok(())
}

fn upload_firmware(path: &PathBuf, confirmed: bool) -> Result<()> {
    if !confirmed {
        bail!("Firmware upload requires explicit confirmation. Run again with --confirm.");
    }
    let firmware = load_and_verify_firmware(path)?;
    upload_firmware_data(firmware)
}

fn upload_firmware_data(firmware: Vec<u8>) -> Result<()> {
    let context = new_context()?;
    let device = find_bootloader_camera(&context)?;
    let handle = device.open().map_err(|error| {
        anyhow!(
            "Could not open the camera through libusb ({error}). On Windows, libusb requires a WinUSB/libusbK driver assigned to the correct interface of the composite device. Do not change MI_00 or MI_01; see the README instructions for MI_02."
        )
    })?;

    println!("\nVG-STC5000 detected. Starting the AIT procedure.");
    println!("Transfer timeout: {} ms; delay between packets: {} ms.", USB_TIMEOUT.as_millis(), AIT_PACKET_DELAY.as_millis());
    let transfer_started = Instant::now();

    // Original AIT loader sends an 8-byte start command: 01 00 03 00 00 00 00 00.
    let mut command = [0u8; 8];
    command[0] = 0x01;
    command[1] = 0x00;
    command[2] = 0x03;
    send_ait_control(&handle, AIT_CMD_FIRMWARE, &command)
        .context("Failed to initialize firmware upload")?;
    println!("[1/3] Initialization command sent.");

    let total_chunks = (firmware.len() + AIT_CHUNK_SIZE - 1) / AIT_CHUNK_SIZE;
    for (index, chunk) in firmware.chunks(AIT_CHUNK_SIZE).enumerate() {
        // The reference C loader always sends 32 bytes. Pad only the final chunk with zeros.
        let mut packet = [0u8; AIT_CHUNK_SIZE];
        packet[..chunk.len()].copy_from_slice(chunk);
        send_ait_control(&handle, AIT_CMD_UPLOAD, &packet).with_context(|| {
            format!(
                "Failed to send firmware packet {}/{} after {:.1} s. The transfer will not be retried automatically because it is not possible to determine whether the device processed the data.",
                index + 1,
                total_chunks,
                transfer_started.elapsed().as_secs_f64()
            )
        })?;

        let completed = index + 1;
        if completed < total_chunks {
            sleep(AIT_PACKET_DELAY);
        }
        if completed % 1000 == 0 || completed == total_chunks {
            let percent = completed * 100 / total_chunks;
            println!(
                "[2/3] Sent {completed}/{total_chunks} packets ({percent}%) | elapsed: {:.1} s",
                transfer_started.elapsed().as_secs_f64()
            );
        }
    }

    // Boot command: 01 01 03 00 00 00 00 00.
    command[1] = 0x01;
    send_ait_control(&handle, AIT_CMD_FIRMWARE, &command)
        .context("Firmware was sent, but the start command failed")?;

    println!("[3/3] Firmware start command sent.");
    println!("Total time for transfer and AIT commands: {:.1} s.", transfer_started.elapsed().as_secs_f64());
    drop(handle);

    println!("\nWaiting for the camera to re-enumerate as 04E8:2066 (up to 20 seconds)...");
    if wait_for_firmware(&context, Duration::from_secs(20))? {
        println!("SUCCESS: the camera reported 04E8:2066. Firmware is running.");
        println!("The camera should now be available to Windows applications that use a camera.");
    } else {
        println!("04E8:2066 was not detected within 20 seconds.");
        println!("Check `samsungcamloader list` and Windows Device Manager. Do not run upload again without diagnosing the issue.");
    }
    Ok(())
}
