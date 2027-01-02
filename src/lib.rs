//! Library to query and control your Logitech Litra lights.
//!
//! # Usage
//!
//! ```
//! use litra::Litra;
//!
//! let context = Litra::new().expect("Failed to initialize litra.");
//! for device in context.get_connected_devices() {
//!     println!("Device {:?}", device.device_type());
//!     if let Ok(handle) = device.open(&context) {
//!         println!("| - Is on: {}", handle.is_on()
//!             .map(|on| if on { "yes" } else { "no" })
//!             .unwrap_or("unknown"));
//!     }
//! }
//! ```

#![warn(unsafe_code)]
#![warn(missing_docs)]
#![cfg_attr(not(debug_assertions), deny(warnings))]
#![deny(rust_2018_idioms)]
#![deny(rust_2021_compatibility)]
#![deny(missing_debug_implementations)]
#![deny(rustdoc::broken_intra_doc_links)]
#![deny(clippy::all)]
#![deny(clippy::explicit_deref_methods)]
#![deny(clippy::explicit_into_iter_loop)]
#![deny(clippy::explicit_iter_loop)]
#![deny(clippy::must_use_candidate)]
#![cfg_attr(not(test), deny(clippy::panic_in_result_fn))]
#![cfg_attr(not(debug_assertions), deny(clippy::used_underscore_binding))]

use hidapi::{BusType, DeviceInfo, HidApi, HidDevice, HidError};
use std::cell::OnceCell;
use std::error::Error;
use std::fmt;
use std::time::{Duration, Instant};

/// Litra context.
///
/// This can be used to list available devices.
pub struct Litra(HidApi);

impl fmt::Debug for Litra {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Litra").finish()
    }
}

impl Litra {
    /// Initialize a new Litra context.
    pub fn new() -> DeviceResult<Self> {
        let hidapi = HidApi::new()?;
        #[cfg(target_os = "macos")]
        hidapi.set_open_exclusive(false);
        Ok(Litra(hidapi))
    }

    /// Returns an [`Iterator`] of cached connected devices supported by this library. To refresh the list of connected devices, use [`Litra::refresh_connected_devices`].
    pub fn get_connected_devices(&self) -> impl Iterator<Item = Device<'_>> {
        let mut devices: Vec<Device<'_>> = self
            .0
            .device_list()
            .filter_map(|device_info| Device::try_from(device_info).ok())
            .collect();
        devices.sort_by_key(|a| a.device_path());
        devices.into_iter()
    }

    /// Refreshes the list of connected devices, returned by [`Litra::get_connected_devices`].
    pub fn refresh_connected_devices(&mut self) -> DeviceResult<()> {
        self.0.refresh_devices()?;
        Ok(())
    }

    /// Retrieve the underlying hidapi context.
    #[must_use]
    pub fn hidapi(&self) -> &HidApi {
        &self.0
    }
}

/// The model of the device.
#[derive(Debug, Clone, Copy, PartialEq, serde::Deserialize, serde::Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
pub enum DeviceType {
    /// Logitech [Litra Glow][glow] streaming light with TrueSoft.
    ///
    /// [glow]: https://www.logitech.com/products/lighting/litra-glow.html
    #[serde(rename = "glow")]
    LitraGlow,
    /// Logitech [Litra Beam][beam] LED streaming key light with TrueSoft.
    ///
    /// [beam]: https://www.logitechg.com/products/cameras-lighting/litra-beam-streaming-light.html
    #[serde(rename = "beam")]
    LitraBeam,
    /// Logitech [Litra Beam LX][beamlx] dual-sided RGB streaming key light.
    ///
    /// [beamlx]: https://www.logitechg.com/products/cameras-lighting/litra-beam-lx-led-light.html
    #[serde(rename = "beam_lx")]
    LitraBeamLX,
}

impl DeviceType {
    /// Returns true if this device type has a colorful back side (only Litra Beam LX).
    #[must_use]
    pub fn has_back_side(&self) -> bool {
        *self == DeviceType::LitraBeamLX
    }
}

impl fmt::Display for DeviceType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DeviceType::LitraGlow => write!(f, "Litra Glow"),
            DeviceType::LitraBeam => write!(f, "Litra Beam"),
            DeviceType::LitraBeamLX => write!(f, "Litra Beam LX"),
        }
    }
}

impl std::str::FromStr for DeviceType {
    type Err = DeviceError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let s_lower = s.to_lowercase().replace(" ", "");
        match s_lower.as_str() {
            "glow" => Ok(DeviceType::LitraGlow),
            "beam" => Ok(DeviceType::LitraBeam),
            "beam_lx" => Ok(DeviceType::LitraBeamLX),
            _ => Err(DeviceError::UnsupportedDeviceType),
        }
    }
}

/// A device-related error.
#[derive(Debug)]
pub enum DeviceError {
    /// Tried to use a device that is not supported.
    Unsupported,
    /// Tried to set an invalid brightness value.
    InvalidBrightness(u16),
    /// Tried to set an invalid temperature value.
    InvalidTemperature(u16),
    /// Tried to set an invalid percentage value.
    InvalidPercentage(u8),
    /// A [`hidapi`] operation failed.
    HidError(HidError),
    /// Tried to parse an unsupported device type.
    UnsupportedDeviceType,
    /// Tried to set an invalid color zone.
    InvalidZone(u8),
    /// Tried to set an invalid color value.
    InvalidColor(String),
}

impl fmt::Display for DeviceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DeviceError::Unsupported => write!(f, "Device is not supported"),
            DeviceError::InvalidBrightness(value) => {
                write!(f, "Brightness {} lm is not supported", value)
            }
            DeviceError::InvalidTemperature(value) => {
                write!(f, "Temperature {} K is not supported", value)
            }
            DeviceError::HidError(error) => write!(f, "HID error occurred: {}", error),
            DeviceError::UnsupportedDeviceType => write!(f, "Unsupported device type"),
            DeviceError::InvalidZone(zone_id) => write!(
                f,
                "Back color zone {} is not valid. Only zones 1-7 are allowed.",
                zone_id
            ),
            DeviceError::InvalidColor(str) => write!(
                f,
                "Back color {} is not valid. Only hexadecimal colors are allowed.",
                str
            ),
            DeviceError::InvalidPercentage(value) => {
                write!(
                    f,
                    "Percentage {}% is not valid. Only values between 0 and 100 are allowed.",
                    value
                )
            }
        }
    }
}

impl Error for DeviceError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        if let DeviceError::HidError(error) = self {
            Some(error)
        } else {
            None
        }
    }
}

impl From<HidError> for DeviceError {
    fn from(error: HidError) -> Self {
        DeviceError::HidError(error)
    }
}

/// The [`Result`] of a Litra device operation.
pub type DeviceResult<T> = Result<T, DeviceError>;

/// A device that can be used.
#[derive(Debug)]
pub struct Device<'a> {
    device_info: &'a DeviceInfo,
    device_type: DeviceType,
}

impl<'a> TryFrom<&'a DeviceInfo> for Device<'a> {
    type Error = DeviceError;

    fn try_from(device_info: &'a DeviceInfo) -> Result<Self, DeviceError> {
        if device_info.vendor_id() != VENDOR_ID || device_info.usage_page() != USAGE_PAGE {
            return Err(DeviceError::Unsupported);
        }
        device_type_from_product_id(device_info.product_id())
            .map(|device_type| Device {
                device_info,
                device_type,
            })
            .ok_or(DeviceError::Unsupported)
    }
}

impl Device<'_> {
    /// The model of the device.
    #[must_use]
    pub fn device_info(&self) -> &DeviceInfo {
        self.device_info
    }

    /// The model of the device.
    #[must_use]
    pub fn device_type(&self) -> DeviceType {
        self.device_type
    }

    /// Returns the device path, which is a unique identifier for the device.
    #[must_use]
    pub fn device_path(&self) -> String {
        self.device_info.path().to_string_lossy().to_string()
    }

    /// Opens the device and returns a [`DeviceHandle`] that can be used for getting and setting the
    /// device status. On macOS, this will open the device in non-exclusive mode.
    pub fn open(&self, context: &Litra) -> DeviceResult<DeviceHandle> {
        let hid_device = self.device_info.open_device(context.hidapi())?;
        Ok(DeviceHandle {
            hid_device,
            device_type: self.device_type,
            device_information: OnceCell::new(),
        })
    }
}

/// The handle of an opened device that can be used for getting and setting the device status.
#[derive(Debug)]
pub struct DeviceHandle {
    hid_device: HidDevice,
    device_type: DeviceType,
    device_information: OnceCell<Option<DeviceInformation>>,
}

impl DeviceHandle {
    /// The model of the device.
    #[must_use]
    pub fn device_type(&self) -> DeviceType {
        self.device_type
    }

    /// The [`HidDevice`] for the device.
    #[must_use]
    pub fn hid_device(&self) -> &HidDevice {
        &self.hid_device
    }

    /// Returns the serial number of the device.
    ///
    /// Some devices, such as the Litra Beam LX, don't provide a serial number over USB, and over
    /// Bluetooth the operating system may provide the Bluetooth address instead. In those cases
    /// this asks the device itself, which returns the serial number printed on its label.
    ///
    /// This may return None if the device doesn't provide a serial number.
    pub fn serial_number(&self) -> DeviceResult<Option<String>> {
        let device_info = self.hid_device.get_device_info()?;
        let system_serial_number = device_info
            .serial_number()
            .filter(|serial| !serial.is_empty())
            .map(String::from);

        let is_bluetooth = matches!(device_info.bus_type(), BusType::Bluetooth);
        if system_serial_number.is_some() && !is_bluetooth {
            return Ok(system_serial_number);
        }

        if let Some(information) = self.device_information()? {
            if information.has_serial_number() {
                let reply =
                    self.query(&generate_get_serial_number_bytes(information.feature_index))?;
                if let Some(serial_number) = parse_serial_number(&reply) {
                    return Ok(Some(serial_number));
                }
            }
        }

        Ok(system_serial_number)
    }

    /// Queries the unit ID of the device, eight hexadecimal digits that are unique to it. It is the
    /// same over USB and Bluetooth.
    ///
    /// This may return None if the device doesn't provide a unit ID.
    pub fn unit_id(&self) -> DeviceResult<Option<String>> {
        Ok(self
            .device_information()?
            .map(|information| information.unit_id()))
    }

    /// Queries the firmware version of the device, as shown in Logitech G HUB, e.g. `1.2.73`.
    ///
    /// This may return None if the device doesn't provide a firmware version.
    pub fn firmware_version(&self) -> DeviceResult<Option<String>> {
        let Some(information) = self.device_information()? else {
            return Ok(None);
        };

        // The device has several entities, such as a bootloader and the firmware itself
        for entity in 0..information.entity_count() {
            let reply = self.query(&generate_get_firmware_information_bytes(
                information.feature_index,
                entity,
            ))?;
            if let Some(firmware_version) = parse_firmware_version(&reply) {
                return Ok(Some(firmware_version));
            }
        }

        Ok(None)
    }

    /// Queries what the device tells about itself. Returns `None` if the device doesn't support
    /// this. The information never changes, so the device is only asked once.
    fn device_information(&self) -> DeviceResult<Option<DeviceInformation>> {
        if let Some(information) = self.device_information.get() {
            return Ok(*information);
        }

        let reply = self.query(&generate_get_feature_index_bytes(
            DEVICE_INFORMATION_FEATURE_ID,
        ))?;
        // An index of zero means that the device doesn't have the feature
        let information = match reply[4] {
            0 => None,
            feature_index => Some(DeviceInformation {
                feature_index,
                reply: self.query(&generate_get_device_information_bytes(feature_index))?,
            }),
        };

        Ok(*self.device_information.get_or_init(|| information))
    }

    /// Returns the unique device path.
    ///
    /// This is a stable identifier that can be used to target a specific device,
    /// even when the device doesn't provide a serial number.
    pub fn device_path(&self) -> DeviceResult<String> {
        match self.hid_device.get_device_info() {
            Ok(device_info) => Ok(device_info.path().to_string_lossy().to_string()),
            Err(error) => Err(DeviceError::HidError(error)),
        }
    }

    /// Sends a request to the device and returns the reply to that request.
    ///
    /// The device's reports are delivered to every process that has it open, so the next report
    /// is not necessarily the reply to our request.
    fn query(&self, request: &Report) -> DeviceResult<Report> {
        // Discard reports that arrived before this request, as they may hold outdated values.
        let mut discarded = [0x00; REPORT_LENGTH];
        while self.hid_device.read_timeout(&mut discarded, 0)? > 0 {}

        // The device sometimes ignores a request that arrives while it is handling another, so ask
        // again if there is no reply.
        for _ in 0..REQUEST_ATTEMPTS {
            self.hid_device.write(request)?;

            let reply = read_reply(request, REPLY_TIMEOUT, |report, timeout| {
                // Round up, so that we never poll with a timeout of zero before the deadline.
                self.hid_device
                    .read_timeout(report, timeout.as_millis() as i32 + 1)
            })?;
            if let Some(reply) = reply {
                return Ok(reply);
            }
        }

        Err(HidError::HidApiError {
            message: "The device did not reply".to_string(),
        }
        .into())
    }

    /// Queries the current power status of the device. Returns `true` if the device is currently on.
    pub fn is_on(&self) -> DeviceResult<bool> {
        let message = generate_is_on_bytes(&self.device_type);

        let response = self.query(&message)?;

        Ok(response[4] == 1)
    }

    /// Sets the power status of the device. Turns the device on if `true` is passed and turns it
    /// of on `false`.
    pub fn set_on(&self, on: bool) -> DeviceResult<()> {
        let message = generate_set_on_bytes(&self.device_type, on);

        self.hid_device.write(&message)?;
        Ok(())
    }

    /// Queries the device's current brightness in Lumen.
    pub fn brightness_in_lumen(&self) -> DeviceResult<u16> {
        let message = generate_get_brightness_in_lumen_bytes(&self.device_type);

        let response = self.query(&message)?;

        Ok(u16::from(response[4]) * 256 + u16::from(response[5]))
    }

    /// Sets the device's brightness in Lumen.
    pub fn set_brightness_in_lumen(&self, brightness_in_lumen: u16) -> DeviceResult<()> {
        if brightness_in_lumen < self.minimum_brightness_in_lumen()
            || brightness_in_lumen > self.maximum_brightness_in_lumen()
        {
            return Err(DeviceError::InvalidBrightness(brightness_in_lumen));
        }

        let message =
            generate_set_brightness_in_lumen_bytes(&self.device_type, brightness_in_lumen);

        self.hid_device.write(&message)?;
        Ok(())
    }

    /// Returns the minimum brightness supported by the device in Lumen.
    #[must_use]
    pub fn minimum_brightness_in_lumen(&self) -> u16 {
        match self.device_type {
            DeviceType::LitraGlow => 20,
            DeviceType::LitraBeam | DeviceType::LitraBeamLX => 30,
        }
    }

    /// Returns the maximum brightness supported by the device in Lumen.
    #[must_use]
    pub fn maximum_brightness_in_lumen(&self) -> u16 {
        match self.device_type {
            DeviceType::LitraGlow => 250,
            DeviceType::LitraBeam | DeviceType::LitraBeamLX => 400,
        }
    }

    /// Queries the device's current color temperature in Kelvin.
    pub fn temperature_in_kelvin(&self) -> DeviceResult<u16> {
        let message = generate_get_temperature_in_kelvin_bytes(&self.device_type);

        let response = self.query(&message)?;
        Ok(u16::from(response[4]) * 256 + u16::from(response[5]))
    }

    /// Sets the device's color temperature in Kelvin.
    pub fn set_temperature_in_kelvin(&self, temperature_in_kelvin: u16) -> DeviceResult<()> {
        if temperature_in_kelvin < self.minimum_temperature_in_kelvin()
            || temperature_in_kelvin > self.maximum_temperature_in_kelvin()
            || !temperature_in_kelvin.is_multiple_of(100)
        {
            return Err(DeviceError::InvalidTemperature(temperature_in_kelvin));
        }

        let message =
            generate_set_temperature_in_kelvin_bytes(&self.device_type, temperature_in_kelvin);

        self.hid_device.write(&message)?;
        Ok(())
    }

    /// Returns the minimum color temperature supported by the device in Kelvin.
    #[must_use]
    pub fn minimum_temperature_in_kelvin(&self) -> u16 {
        MINIMUM_TEMPERATURE_IN_KELVIN
    }

    /// Returns the maximum color temperature supported by the device in Kelvin.
    #[must_use]
    pub fn maximum_temperature_in_kelvin(&self) -> u16 {
        MAXIMUM_TEMPERATURE_IN_KELVIN
    }

    /// Sets the color of one or more of the zones on the colorful back side of the Litra Beam LX. Only Litra Beam LX devices are supported.
    pub fn set_back_color(&self, zone_id: u8, red: u8, green: u8, blue: u8) -> DeviceResult<()> {
        if self.device_type != DeviceType::LitraBeamLX {
            return Err(DeviceError::UnsupportedDeviceType);
        }

        // The device is divided into 7 sections
        if zone_id == 0 || zone_id > 7 {
            return Err(DeviceError::InvalidZone(zone_id));
        }

        // The device seems to freak out if these values are 0, prevent it
        let message = generate_set_back_color_bytes(zone_id, red.max(1), green.max(1), blue.max(1));

        self.hid_device.write(&message)?;
        self.hid_device.write(&generate_show_back_color_bytes())?;
        Ok(())
    }

    /// Sets all zones on the colorful back side of the Litra Beam LX to the same color. The zones change together, unlike with one call to [`DeviceHandle::set_back_color`] per zone. Only Litra Beam LX devices are supported.
    pub fn set_back_color_for_all_zones(&self, red: u8, green: u8, blue: u8) -> DeviceResult<()> {
        if self.device_type != DeviceType::LitraBeamLX {
            return Err(DeviceError::UnsupportedDeviceType);
        }

        // The device seems to freak out if these values are 0, prevent it
        let message =
            generate_set_back_color_for_all_zones_bytes(red.max(1), green.max(1), blue.max(1));

        self.hid_device.write(&message)?;
        self.hid_device.write(&generate_show_back_color_bytes())?;
        Ok(())
    }

    /// Sets the brightness of the colorful back side of the Litra Beam LX to a percentage value. Only Litra Beam LX devices are supported.
    pub fn set_back_brightness_percentage(&self, brightness: u8) -> DeviceResult<()> {
        if self.device_type != DeviceType::LitraBeamLX {
            return Err(DeviceError::UnsupportedDeviceType);
        }
        if brightness == 0 || brightness > 100 {
            return Err(DeviceError::InvalidPercentage(brightness));
        }

        let message = generate_set_back_brightness_percentage_bytes(brightness);

        self.hid_device.write(&message)?;
        Ok(())
    }

    /// Sets the power status of the colorful back side of the Litra Beam LX. Only Litra Beam LX devices are supported.
    /// Turns the device on if `true` is passed and turns it off on `false`.
    pub fn set_back_on(&self, on: bool) -> DeviceResult<()> {
        if self.device_type != DeviceType::LitraBeamLX {
            return Err(DeviceError::UnsupportedDeviceType);
        }
        let message = generate_set_back_on_bytes(on);

        self.hid_device.write(&message)?;
        Ok(())
    }

    /// Queries the current power status of the colorful back side of the Litra Beam LX. Returns `true` if the back light is currently on. Only Litra Beam LX devices are supported.
    pub fn is_back_on(&self) -> DeviceResult<bool> {
        if self.device_type != DeviceType::LitraBeamLX {
            return Err(DeviceError::UnsupportedDeviceType);
        }
        let message = generate_get_back_on_bytes();

        let response = self.query(&message)?;

        Ok(response[4] == 1)
    }

    /// Queries the brightness of the colorful back side of the Litra Beam LX as a percentage. Only Litra Beam LX devices are supported.
    pub fn back_brightness_percentage(&self) -> DeviceResult<u8> {
        if self.device_type != DeviceType::LitraBeamLX {
            return Err(DeviceError::UnsupportedDeviceType);
        }
        let message = generate_get_back_brightness_percentage_bytes();

        let response = self.query(&message)?;

        // The brightness is returned as a 16-bit value but represents a percentage
        let brightness = u16::from(response[4]) * 256 + u16::from(response[5]);
        Ok(brightness as u8)
    }
}

const REPORT_LENGTH: usize = 20;
type Report = [u8; REPORT_LENGTH];

/// How long to wait for the device to reply before sending a request again.
const REPLY_TIMEOUT: Duration = Duration::from_millis(500);

/// How many times to send a request before giving up.
const REQUEST_ATTEMPTS: usize = 5;

/// The number of bytes at the start of a request that the device repeats in its reply: the report
/// ID, device index, feature index, and function and software ID.
const HEADER_LENGTH: usize = 4;

/// The feature index that the device uses in a reply to report an error. It is followed by the
/// feature index and function of the failed request, and then an error code.
const ERROR_FEATURE_INDEX: u8 = 0xff;

/// Reads reports using `read` until one is the reply to `request`, skipping all others. Returns
/// `None` if there is no reply within `timeout`.
///
/// `read` is given the remaining time to wait, and returns the number of bytes read, or zero if no
/// report arrived in time.
fn read_reply(
    request: &Report,
    timeout: Duration,
    mut read: impl FnMut(&mut Report, Duration) -> Result<usize, HidError>,
) -> DeviceResult<Option<Report>> {
    let deadline = Instant::now() + timeout;
    let error_header = [
        request[0],
        request[1],
        ERROR_FEATURE_INDEX,
        request[2],
        request[3],
    ];

    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok(None);
        }

        let mut report = [0x00; REPORT_LENGTH];
        let length = read(&mut report, remaining)?;

        if report[..length].starts_with(&request[..HEADER_LENGTH]) {
            return Ok(Some(report));
        }
        if report[..length].starts_with(&error_header) {
            return Err(HidError::HidApiError {
                message: format!("The device returned error code {}", report[5]),
            }
            .into());
        }
    }
}

/// The HID++ feature that tells the device's serial number, unit ID and firmware version. Its index
/// differs between devices, so it has to be looked up.
const DEVICE_INFORMATION_FEATURE_ID: u16 = 0x0003;

/// What a device tells about itself through the device information feature.
#[derive(Debug, Clone, Copy)]
struct DeviceInformation {
    feature_index: u8,
    reply: Report,
}

impl DeviceInformation {
    fn entity_count(&self) -> u8 {
        self.reply[HEADER_LENGTH].min(MAXIMUM_ENTITY_COUNT)
    }

    fn unit_id(&self) -> String {
        self.reply[HEADER_LENGTH + 1..HEADER_LENGTH + 5]
            .iter()
            .map(|byte| format!("{:02x}", byte))
            .collect()
    }

    /// Returns true if the device can be asked for its serial number.
    fn has_serial_number(&self) -> bool {
        // The capabilities are in byte 14 after the header
        self.reply[HEADER_LENGTH + 14] & 0x01 != 0
    }
}

/// The most entities to ask for their firmware information. Each one needs its own software ID, see
/// [`generate_get_firmware_information_bytes`].
const MAXIMUM_ENTITY_COUNT: u8 = 8;

/// Returns the firmware version from a reply about one of the device's entities, or `None` if the
/// entity isn't the firmware.
fn parse_firmware_version(reply: &Report) -> Option<String> {
    let entity = &reply[HEADER_LENGTH..];
    let is_firmware = entity[0] & 0x0f == 0;
    // The version is stored as decimal digits, so 0x73 means 73
    let is_decimal = entity[4..8]
        .iter()
        .all(|byte| byte >> 4 <= 9 && byte & 0x0f <= 9);

    (is_firmware && is_decimal).then(|| {
        let build = u16::from_be_bytes([entity[6], entity[7]]);
        format!("{:x}.{:x}.{:x}", entity[4], entity[5], build)
    })
}

fn parse_serial_number(reply: &Report) -> Option<String> {
    let serial_number: String = reply[HEADER_LENGTH..HEADER_LENGTH + 12]
        .iter()
        .take_while(|byte| byte.is_ascii_graphic())
        .map(|byte| char::from(*byte))
        .collect();
    (!serial_number.is_empty()).then_some(serial_number)
}

const VENDOR_ID: u16 = 0x046d;
const USAGE_PAGE: u16 = 0xff43;

fn device_type_from_product_id(product_id: u16) -> Option<DeviceType> {
    match product_id {
        0xc900 => DeviceType::LitraGlow.into(),
        0xc901 => DeviceType::LitraBeam.into(),
        0xb901 => DeviceType::LitraBeam.into(),
        0xc903 => DeviceType::LitraBeamLX.into(),
        0xb903 => DeviceType::LitraBeamLX.into(),
        _ => None,
    }
}

const MINIMUM_TEMPERATURE_IN_KELVIN: u16 = 2700;
const MAXIMUM_TEMPERATURE_IN_KELVIN: u16 = 6500;

fn generate_is_on_bytes(device_type: &DeviceType) -> [u8; 20] {
    match device_type {
        DeviceType::LitraGlow | DeviceType::LitraBeam => [
            0x11, 0xff, 0x04, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ],
        DeviceType::LitraBeamLX => [
            0x11, 0xff, 0x06, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ],
    }
}

fn generate_get_brightness_in_lumen_bytes(device_type: &DeviceType) -> [u8; 20] {
    match device_type {
        DeviceType::LitraGlow | DeviceType::LitraBeam => [
            0x11, 0xff, 0x04, 0x31, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ],
        DeviceType::LitraBeamLX => [
            0x11, 0xff, 0x06, 0x31, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ],
    }
}

fn generate_get_temperature_in_kelvin_bytes(device_type: &DeviceType) -> [u8; 20] {
    match device_type {
        DeviceType::LitraGlow | DeviceType::LitraBeam => [
            0x11, 0xff, 0x04, 0x81, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ],
        DeviceType::LitraBeamLX => [
            0x11, 0xff, 0x06, 0x81, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ],
    }
}

fn generate_set_on_bytes(device_type: &DeviceType, on: bool) -> [u8; 20] {
    let on_byte = if on { 0x01 } else { 0x00 };
    match device_type {
        DeviceType::LitraGlow | DeviceType::LitraBeam => [
            0x11, 0xff, 0x04, 0x1c, on_byte, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ],
        DeviceType::LitraBeamLX => [
            0x11, 0xff, 0x06, 0x1c, on_byte, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ],
    }
}

fn generate_set_brightness_in_lumen_bytes(
    device_type: &DeviceType,
    brightness_in_lumen: u16,
) -> [u8; 20] {
    let brightness_bytes = brightness_in_lumen.to_be_bytes();

    match device_type {
        DeviceType::LitraGlow | DeviceType::LitraBeam => [
            0x11,
            0xff,
            0x04,
            0x4c,
            brightness_bytes[0],
            brightness_bytes[1],
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
        ],
        DeviceType::LitraBeamLX => [
            0x11,
            0xff,
            0x06,
            0x4c,
            brightness_bytes[0],
            brightness_bytes[1],
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
        ],
    }
}

fn generate_set_temperature_in_kelvin_bytes(
    device_type: &DeviceType,
    temperature_in_kelvin: u16,
) -> [u8; 20] {
    let temperature_bytes = temperature_in_kelvin.to_be_bytes();

    match device_type {
        DeviceType::LitraGlow | DeviceType::LitraBeam => [
            0x11,
            0xff,
            0x04,
            0x9c,
            temperature_bytes[0],
            temperature_bytes[1],
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
        ],
        DeviceType::LitraBeamLX => [
            0x11,
            0xff,
            0x06,
            0x9c,
            temperature_bytes[0],
            temperature_bytes[1],
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
            0x00,
        ],
    }
}

fn generate_set_back_color_bytes(zone_id: u8, red: u8, green: u8, blue: u8) -> [u8; 20] {
    [
        0x11, 0xff, 0x0C, 0x1B, zone_id, red, green, blue, 0xFF, 0x00, 0x00, 0x00, 0xFF, 0x00,
        0x00, 0x00, 0xFF, 0x00, 0x00, 0x00,
    ]
}

/// Sets one color for a list of zones: the color, followed by the zone numbers.
fn generate_set_back_color_for_all_zones_bytes(red: u8, green: u8, blue: u8) -> [u8; 20] {
    [
        0x11, 0xff, 0x0C, 0x6B, red, green, blue, 1, 2, 3, 4, 5, 6, 7, 0, 0, 0, 0, 0, 0,
    ]
}

/// The device holds back new colors until it receives this.
fn generate_show_back_color_bytes() -> [u8; 20] {
    [
        0x11, 0xff, 0x0C, 0x7B, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ]
}

fn generate_set_back_brightness_percentage_bytes(brightness: u8) -> [u8; 20] {
    [
        0x11, 0xff, 0x0a, 0x2b, 0x00, brightness, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ]
}

fn generate_set_back_on_bytes(on: bool) -> [u8; 20] {
    [
        0x11,
        0xff,
        0x0a,
        0x4b,
        if on { 1 } else { 0 },
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
    ]
}

fn generate_get_back_on_bytes() -> [u8; 20] {
    [
        0x11, 0xff, 0x0a, 0x3b, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00,
    ]
}

fn generate_get_back_brightness_percentage_bytes() -> [u8; 20] {
    [
        0x11, 0xff, 0x0a, 0x1b, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00,
    ]
}

fn generate_get_feature_index_bytes(feature_id: u16) -> [u8; 20] {
    let feature_id_bytes = feature_id.to_be_bytes();

    [
        0x11,
        0xff,
        0x00,
        0x01,
        feature_id_bytes[0],
        feature_id_bytes[1],
        0x00,
        0x00,
        0x00,
        0x00,
        0x00,
        0x00,
        0x00,
        0x00,
        0x00,
        0x00,
        0x00,
        0x00,
        0x00,
        0x00,
    ]
}

fn generate_get_device_information_bytes(feature_index: u8) -> [u8; 20] {
    [
        0x11,
        0xff,
        feature_index,
        0x01,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
    ]
}

/// The reply doesn't say which entity it is about. Another process may be asking about a different
/// one, so each entity gets its own software ID (the lower half of the fourth byte).
fn generate_get_firmware_information_bytes(feature_index: u8, entity: u8) -> [u8; 20] {
    [
        0x11,
        0xff,
        feature_index,
        0x10 | (entity + 1),
        entity,
        0x00,
        0x00,
        0x00,
        0x00,
        0x00,
        0x00,
        0x00,
        0x00,
        0x00,
        0x00,
        0x00,
        0x00,
        0x00,
        0x00,
        0x00,
    ]
}

fn generate_get_serial_number_bytes(feature_index: u8) -> [u8; 20] {
    [
        0x11,
        0xff,
        feature_index,
        0x21,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    // Replies captured from a Litra Beam LX, with the unit ID and serial number replaced
    const DEVICE_INFORMATION_REPLY: Report = [
        0x11, 0xff, 0x02, 0x01, 0x04, 0x01, 0x23, 0x45, 0x67, 0x00, 0x0a, 0xb9, 0x03, 0xc9, 0x03,
        0x00, 0x00, 0x00, 0x01, 0x00,
    ];
    const SERIAL_NUMBER_REPLY: Report = [
        0x11, 0xff, 0x02, 0x21, 0x31, 0x32, 0x33, 0x34, 0x41, 0x42, 0x43, 0x44, 0x35, 0x36, 0x37,
        0x38, 0x00, 0x00, 0x00, 0x00,
    ];

    #[test]
    fn test_device_information_has_serial_number() {
        let mut information = DeviceInformation {
            feature_index: 0x02,
            reply: DEVICE_INFORMATION_REPLY,
        };
        assert!(information.has_serial_number());

        information.reply[18] = 0x00;
        assert!(!information.has_serial_number());
    }

    #[test]
    fn test_device_information_unit_id() {
        let information = DeviceInformation {
            feature_index: 0x02,
            reply: DEVICE_INFORMATION_REPLY,
        };
        assert_eq!(information.entity_count(), 4);
        assert_eq!(information.unit_id(), "01234567");
    }

    #[test]
    fn test_parse_firmware_version() {
        let bootloader: Report = [
            0x11, 0xff, 0x02, 0x11, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ];
        let mut firmware: Report = [
            0x11, 0xff, 0x02, 0x12, 0x00, 0x49, 0x4c, 0x4c, 0x01, 0x02, 0x00, 0x73, 0x01, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ];
        assert_eq!(parse_firmware_version(&bootloader), None);
        assert_eq!(
            parse_firmware_version(&firmware),
            Some("1.2.73".to_string())
        );

        firmware[11] = 0x7a;
        assert_eq!(parse_firmware_version(&firmware), None);
    }

    #[test]
    fn test_firmware_information_requests_can_be_told_apart() {
        let first = generate_get_firmware_information_bytes(0x02, 0);
        let second = generate_get_firmware_information_bytes(0x02, 1);
        assert_ne!(first[..HEADER_LENGTH], second[..HEADER_LENGTH]);
    }

    #[test]
    fn test_parse_serial_number() {
        assert_eq!(
            parse_serial_number(&SERIAL_NUMBER_REPLY),
            Some("1234ABCD5678".to_string())
        );

        let mut empty = SERIAL_NUMBER_REPLY;
        empty[4..].fill(0x00);
        assert_eq!(parse_serial_number(&empty), None);
    }

    // The start of reports captured from a Litra Glow
    const IS_ON_REPLY: &[u8] = &[0x11, 0xff, 0x04, 0x01, 0x01, 0x00];
    const BRIGHTNESS_REPLY: &[u8] = &[0x11, 0xff, 0x04, 0x31, 0x00, 0x70];
    const TEMPERATURE_REPLY: &[u8] = &[0x11, 0xff, 0x04, 0x81, 0x10, 0x68];
    const SET_BRIGHTNESS_REPLY: &[u8] = &[0x11, 0xff, 0x04, 0x4c, 0x00, 0x00];

    fn read_reply_from(request: &Report, reports: &[&[u8]]) -> DeviceResult<Option<Report>> {
        let mut reports: VecDeque<_> = reports.iter().collect();
        read_reply(
            request,
            Duration::from_millis(20),
            |buffer, timeout| match reports.pop_front() {
                Some(report) => {
                    buffer[..report.len()].copy_from_slice(report);
                    Ok(buffer.len())
                }
                None => {
                    std::thread::sleep(timeout);
                    Ok(0)
                }
            },
        )
    }

    #[test]
    fn test_read_reply_skips_replies_to_other_requests() {
        let reports = [
            IS_ON_REPLY,
            SET_BRIGHTNESS_REPLY,
            TEMPERATURE_REPLY,
            BRIGHTNESS_REPLY,
        ];
        let request = generate_get_brightness_in_lumen_bytes(&DeviceType::LitraGlow);
        let reply = read_reply_from(&request, &reports).unwrap().unwrap();
        assert_eq!(&reply[..6], BRIGHTNESS_REPLY);
    }

    #[test]
    fn test_read_reply_times_out_without_a_matching_reply() {
        let request = generate_is_on_bytes(&DeviceType::LitraGlow);
        let reply = read_reply_from(&request, &[BRIGHTNESS_REPLY]).unwrap();
        assert!(reply.is_none());
    }

    #[test]
    fn test_read_reply_returns_errors_for_this_request_only() {
        let request = generate_is_on_bytes(&DeviceType::LitraGlow);
        let other_error: &[u8] = &[0x11, 0xff, 0xff, 0x04, 0xf1, 0x07];
        let own_error: &[u8] = &[0x11, 0xff, 0xff, 0x04, 0x01, 0x07];

        let reply = read_reply_from(&request, &[other_error, IS_ON_REPLY])
            .unwrap()
            .unwrap();
        assert_eq!(&reply[..6], IS_ON_REPLY);

        let error = read_reply_from(&request, &[own_error]).unwrap_err();
        assert!(error.to_string().contains("error code 7"));
    }

    #[test]
    fn maps_product_ids_to_device_types() {
        assert_eq!(
            device_type_from_product_id(0xc900),
            Some(DeviceType::LitraGlow)
        );
        assert_eq!(
            device_type_from_product_id(0xc901),
            Some(DeviceType::LitraBeam)
        );
        assert_eq!(
            device_type_from_product_id(0xb901),
            Some(DeviceType::LitraBeam)
        );
        assert_eq!(
            device_type_from_product_id(0xc903),
            Some(DeviceType::LitraBeamLX)
        );
        assert_eq!(
            device_type_from_product_id(0xb903),
            Some(DeviceType::LitraBeamLX)
        );
        assert_eq!(device_type_from_product_id(0x0000), None);
    }

    #[test]
    fn sets_the_back_color_of_all_zones_in_one_message() {
        let message = generate_set_back_color_for_all_zones_bytes(0xff, 0x80, 0x01);
        assert_eq!(message[..4], [0x11, 0xff, 0x0c, 0x6b]);
        assert_eq!(message[4..7], [0xff, 0x80, 0x01]);
        assert_eq!(message[7..14], [1, 2, 3, 4, 5, 6, 7]);
        assert_eq!(message[14..], [0; 6]);
    }
}
