use playterm_i18n::t;
use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SerialParity {
    #[default]
    None,
    Odd,
    Even,
}

impl SerialParity {
    pub const ALL: [SerialParity; 3] = [SerialParity::None, SerialParity::Odd, SerialParity::Even];

    fn letter(self) -> char {
        match self {
            SerialParity::None => 'N',
            SerialParity::Odd => 'O',
            SerialParity::Even => 'E',
        }
    }
}

impl fmt::Display for SerialParity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            SerialParity::None => t!("common.none"),
            SerialParity::Odd => t!("serial.odd"),
            SerialParity::Even => t!("serial.even"),
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SerialFlow {
    #[default]
    None,
    /// RTS/CTS
    Hardware,
    /// XON/XOFF
    Software,
}

impl SerialFlow {
    pub const ALL: [SerialFlow; 3] = [SerialFlow::None, SerialFlow::Hardware, SerialFlow::Software];
}

impl fmt::Display for SerialFlow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            SerialFlow::None => t!("common.none"),
            SerialFlow::Hardware => t!("serial.hardware_rts_cts"),
            SerialFlow::Software => t!("serial.software_xon_xoff"),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SerialSettings {
    /// Port name, e.g. `COM3`.
    pub port: String,
    pub baud: u32,
    /// 5–8
    pub data_bits: u8,
    pub parity: SerialParity,
    /// 1 or 2
    pub stop_bits: u8,
    pub flow: SerialFlow,
    /// DTR level set once the port is open. Some console cables and boards reset or stay
    /// silent while it is on (or off).
    #[serde(skip_serializing_if = "is_true")]
    pub dtr: bool,
    /// RTS level set once the port is open; the driver owns it under hardware flow control.
    #[serde(skip_serializing_if = "is_true")]
    pub rts: bool,
    /// How long the line is held in the break state, in milliseconds.
    #[serde(skip_serializing_if = "is_default_break")]
    pub break_ms: u32,
    /// Shows what is typed in the terminal, for devices that do not echo it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub local_echo: bool,
}

fn is_true(v: &bool) -> bool {
    *v
}

fn is_default_break(v: &u32) -> bool {
    *v == SerialSettings::DEFAULT_BREAK_MS
}

impl Default for SerialSettings {
    /// 9600 8N1, the usual console setting of network equipment.
    fn default() -> Self {
        Self {
            port: String::new(),
            baud: 9600,
            data_bits: 8,
            parity: SerialParity::None,
            stop_bits: 1,
            flow: SerialFlow::None,
            dtr: true,
            rts: true,
            break_ms: Self::DEFAULT_BREAK_MS,
            local_echo: false,
        }
    }
}

impl SerialSettings {
    pub const COMMON_BAUD_RATES: [u32; 9] = [1200, 2400, 4800, 9600, 19200, 38400, 57600, 115200, 921600];
    /// Devices expect 250–500 ms; some boards (U-Boot, ROMMON on old routers) want longer.
    pub const DEFAULT_BREAK_MS: u32 = 300;
    pub const MIN_BREAK_MS: u32 = 50;
    pub const MAX_BREAK_MS: u32 = 5000;

    /// The break length, kept within the range the form offers.
    pub fn break_duration(&self) -> std::time::Duration {
        std::time::Duration::from_millis(self.break_ms.clamp(Self::MIN_BREAK_MS, Self::MAX_BREAK_MS).into())
    }

    /// Whether the app sets RTS: under hardware flow control the driver does.
    pub fn controls_rts(&self) -> bool {
        self.flow != SerialFlow::Hardware
    }

    /// `9600 8N1` style summary.
    pub fn line_summary(&self) -> String {
        format!("{} {}{}{}", self.baud, self.data_bits, self.parity.letter(), self.stop_bits)
    }
}
