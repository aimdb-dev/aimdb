//! Shared Data Types for KNX Demo
//!
//! These types work in both `std` and `no_std` environments using `alloc::string::String`.

extern crate alloc;

use alloc::string::String;

use serde::{Deserialize, Serialize};

// ============================================================================
// TEMPERATURE READING (DPT 9.001)
// ============================================================================

/// Temperature reading from a KNX sensor
///
/// Uses DPT 9.001 (2-byte floating point) for temperature values.
/// The location field identifies which sensor this reading came from.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TemperatureReading {
    /// Sensor location identifier (e.g., "Living Room", "Kitchen")
    pub location: String,
    /// Temperature in degrees Celsius
    pub celsius: f32,
}

impl TemperatureReading {
    /// Create a new temperature reading
    pub fn new(location: &str, celsius: f32) -> Self {
        Self {
            location: location.into(),
            celsius,
        }
    }

    /// Get display string for the temperature, rounded to tenths
    ///
    /// Integer formatting only, so it stays cheap on embedded targets.
    pub fn celsius_display(&self) -> String {
        let half = if self.celsius < 0.0 { -0.5 } else { 0.5 };
        let tenths = (self.celsius * 10.0 + half) as i32;
        let sign = if tenths < 0 { "-" } else { "" };
        let tenths = tenths.unsigned_abs();
        alloc::format!("{sign}{}.{}", tenths / 10, tenths % 10)
    }
}

// ============================================================================
// LIGHT STATE (DPT 1.001 - Inbound)
// ============================================================================

/// Light switch state received from KNX bus
///
/// Uses DPT 1.001 (1-bit boolean) for switch state.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LightState {
    /// KNX group address this state came from (e.g., "1/0/7")
    pub group_address: String,
    /// Whether the light is on
    pub is_on: bool,
}

impl LightState {
    /// Create a new light state
    pub fn new(group_address: &str, is_on: bool) -> Self {
        Self {
            group_address: group_address.into(),
            is_on,
        }
    }

    /// Get display string for the state
    pub fn state_display(&self) -> &'static str {
        if self.is_on { "ON ✨" } else { "OFF" }
    }
}

// ============================================================================
// LIGHT CONTROL (DPT 1.001 - Outbound)
// ============================================================================

/// Light control command to send to KNX bus
///
/// Uses DPT 1.001 (1-bit boolean) for switch command.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LightControl {
    /// Target KNX group address (e.g., "1/0/6")
    pub group_address: String,
    /// Desired state: true = on, false = off
    pub is_on: bool,
}

impl LightControl {
    /// Create a new light control command
    pub fn new(group_address: &str, is_on: bool) -> Self {
        Self {
            group_address: group_address.into(),
            is_on,
        }
    }

    /// Get display string for the command
    pub fn state_display(&self) -> &'static str {
        if self.is_on { "ON ✨" } else { "OFF" }
    }
}

// ============================================================================
// BUTTON EVENT
// ============================================================================

/// What a push button yields: one press. An input's event, not a record;
/// [`LightControl`] is built from it with `From`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ButtonEvent {
    /// Presses since start, counting from 1.
    pub press: u32,
}

/// Each press toggles the light on group address 1/0/6: odd presses switch
/// it on, even ones off.
impl From<ButtonEvent> for LightControl {
    fn from(event: ButtonEvent) -> Self {
        LightControl::new(addresses::LIGHT_CONTROL, event.press % 2 == 1)
    }
}

// ============================================================================
// KNX GROUP ADDRESS CONSTANTS
// ============================================================================

/// Common KNX group addresses used in the demo
pub mod addresses {
    // Temperature sensors (DPT 9.001)
    pub const TEMP_LIVING_ROOM: &str = "9/1/0";
    pub const TEMP_BEDROOM: &str = "9/0/1";
    pub const TEMP_KITCHEN: &str = "9/1/2";

    // Light status feedback (DPT 1.001)
    pub const LIGHT_MAIN_STATUS: &str = "1/0/7";
    pub const LIGHT_HALLWAY_STATUS: &str = "1/0/8";

    // Light control (DPT 1.001)
    pub const LIGHT_CONTROL: &str = "1/0/6";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temperatures_display_rounded_to_tenths_with_their_sign() {
        for (celsius, expected) in [
            (22.199999, "22.2"),
            (21.75, "21.8"),
            (19.99, "20.0"),
            (-0.5, "-0.5"),
            (-19.99, "-20.0"),
            (-0.01, "0.0"),
        ] {
            let reading = TemperatureReading::new("Living Room", celsius);
            assert_eq!(reading.celsius_display(), expected, "{celsius}");
        }
    }

    #[test]
    fn button_presses_toggle_the_light() {
        let control = |press| LightControl::from(ButtonEvent { press });
        assert!(control(1).is_on);
        assert!(!control(2).is_on);
        assert!(control(3).is_on);
        assert_eq!(control(1).group_address, addresses::LIGHT_CONTROL);
    }
}
