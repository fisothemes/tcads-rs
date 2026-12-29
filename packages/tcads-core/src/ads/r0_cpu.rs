use super::error::{AdsR0CpuLatencyError, AdsR0CpuSettingsError};

/// CPU settings of the Ring 0 real-time core, returned by a
/// [`R0_REALTIME_CPU_SETTINGS`](super::IndexOffset::R0_REALTIME_CPU_SETTINGS) read.
///
/// # Wire Format
///
/// | Offset | Size | Field           |
/// |--------|------|-----------------|
/// | 0      | 4    | `windows_cpus`  |
/// | 4      | 4    | `isolated_cpus` |
/// | 8      | 8    | `affinity_mask` |
/// | 16     | 4    | `realtime_cpus` |
/// | 20     | 4    | `cpu_type`      |
/// | 24     | 4    | `cpu_family`    |
/// | 28     | 4    | `cpu_frequency` |
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AdsR0CpuSettings {
    windows_cpus: u32,
    isolated_cpus: u32,
    affinity_mask: u64,
    realtime_cpus: u32,
    cpu_type: u32,
    cpu_family: u32,
    cpu_frequency: u32,
}

impl AdsR0CpuSettings {
    /// Wire length of [`AdsR0CpuSettings`] in bytes.
    pub const LENGTH: usize = 32;

    /// Returns the number of cores Windows can use.
    pub fn windows_cpus(&self) -> u32 {
        self.windows_cpus
    }

    /// Returns the number of cores Windows can't use.
    pub fn isolated_cpus(&self) -> u32 {
        self.isolated_cpus
    }

    /// Returns the cores used for real-time, one bit for each core.
    pub fn affinity_mask(&self) -> u64 {
        self.affinity_mask
    }

    /// Returns the number of cores used for real-time.
    pub fn realtime_cpus(&self) -> u32 {
        self.realtime_cpus
    }

    /// Returns the raw CPU type.
    pub fn cpu_type(&self) -> u32 {
        self.cpu_type
    }

    /// Returns the raw CPU family.
    pub fn cpu_family(&self) -> u32 {
        self.cpu_family
    }

    /// Returns the CPU frequency in MHz.
    pub fn cpu_frequency(&self) -> u32 {
        self.cpu_frequency
    }

    /// Tries to parse [`AdsR0CpuSettings`] from a byte slice.
    pub fn try_from_slice(data: &[u8]) -> Result<Self, AdsR0CpuSettingsError> {
        if data.len() != Self::LENGTH {
            return Err(AdsR0CpuSettingsError::UnexpectedLength {
                expected: Self::LENGTH,
                got: data.len(),
            });
        }

        let u32_at =
            |i: usize| u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);

        Ok(Self {
            windows_cpus: u32_at(0),
            isolated_cpus: u32_at(4),
            affinity_mask: u64::from(u32_at(8)) | u64::from(u32_at(12)) << 32,
            realtime_cpus: u32_at(16),
            cpu_type: u32_at(20),
            cpu_family: u32_at(24),
            cpu_frequency: u32_at(28),
        })
    }
}

impl TryFrom<&[u8]> for AdsR0CpuSettings {
    type Error = AdsR0CpuSettingsError;

    fn try_from(data: &[u8]) -> Result<Self, Self::Error> {
        Self::try_from_slice(data)
    }
}

/// Latency of the Ring 0 real-time core, returned by a
/// [`R0_REALTIME_READ_LATENCY`](super::IndexOffset::R0_REALTIME_READ_LATENCY) read.
///
/// The values are raw. Their unit is not documented by Beckhoff.
///
/// # Wire Format
///
/// | Offset | Size | Field     |
/// |--------|------|-----------|
/// | 0      | 4    | `current` |
/// | 4      | 4    | `maximum` |
/// | 8      | 4    | `limit`   |
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AdsR0CpuLatency {
    current: u32,
    maximum: u32,
    limit: u32,
}

impl AdsR0CpuLatency {
    /// Wire length of [`AdsR0CpuLatency`] in bytes.
    pub const LENGTH: usize = 12;

    /// Returns the current latency.
    pub fn current(&self) -> u32 {
        self.current
    }

    /// Returns the highest latency since the last reset.
    ///
    /// Any ADS client can reset it, so it may cover only a short time.
    pub fn maximum(&self) -> u32 {
        self.maximum
    }

    /// Returns the configured limit, `0` if there is none.
    pub fn limit(&self) -> u32 {
        self.limit
    }

    /// Tries to parse [`AdsR0CpuLatency`] from a byte slice.
    pub fn try_from_slice(data: &[u8]) -> Result<Self, AdsR0CpuLatencyError> {
        if data.len() != Self::LENGTH {
            return Err(AdsR0CpuLatencyError::UnexpectedLength {
                expected: Self::LENGTH,
                got: data.len(),
            });
        }

        let u32_at =
            |i: usize| u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);

        Ok(Self {
            current: u32_at(0),
            maximum: u32_at(4),
            limit: u32_at(8),
        })
    }
}

impl TryFrom<&[u8]> for AdsR0CpuLatency {
    type Error = AdsR0CpuLatencyError;

    fn try_from(data: &[u8]) -> Result<Self, Self::Error> {
        Self::try_from_slice(data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_settings() {
        let data: Vec<u8> = [11u32, 1, 0x800, 1, 2, 3, 4, 3800]
            .iter()
            .flat_map(|n| n.to_le_bytes())
            .collect();

        let settings = AdsR0CpuSettings::try_from_slice(&data).unwrap();

        assert_eq!(settings.windows_cpus(), 11);
        assert_eq!(settings.isolated_cpus(), 1);
        assert_eq!(settings.affinity_mask(), 0x1_0000_0800);
        assert_eq!(settings.realtime_cpus(), 2);
        assert_eq!(settings.cpu_type(), 3);
        assert_eq!(settings.cpu_family(), 4);
        assert_eq!(settings.cpu_frequency(), 3800);
    }

    #[test]
    fn decodes_latency() {
        let data: Vec<u8> = [1u32, 2, 3].iter().flat_map(|n| n.to_le_bytes()).collect();
        let latency = AdsR0CpuLatency::try_from_slice(&data).unwrap();
        assert_eq!(
            (latency.current(), latency.maximum(), latency.limit()),
            (1, 2, 3)
        );
    }

    #[test]
    fn rejects_wrong_length() {
        assert!(AdsR0CpuSettings::try_from_slice(&[0; 31]).is_err());
        assert!(AdsR0CpuLatency::try_from_slice(&[0; 8]).is_err());
    }
}
