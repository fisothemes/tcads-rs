use super::error::AdsTaskAccountError;
use std::time::Duration;

/// How often a real-time task ran and how much CPU time it used, returned by a
/// [`TASK_DATA`](super::IndexGroup::TASK_DATA) read.
///
/// All values count up and start again at `0` after the highest `u32`. The times do so after about
/// 7 minutes of CPU time. Compare two reads with [`since`](Self::since), which allows for that.
///
/// # Wire Format
///
/// | Offset | Size | Field         | Description                                   |
/// |--------|------|---------------|-----------------------------------------------|
/// | 0      | 4    | `cycle_count` | Number of cycles                              |
/// | 4      | 4    | `cpu_time`    | Net CPU time in 100 ns                        |
/// | 8      | 4    | `total_time`  | Gross time in 100 ns                          |
/// | 12     | 4    | `reserved`    | Reserved                                      |
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AdsTaskAccount {
    cycle_count: u32,
    cpu_time: u32,
    total_time: u32,
    reserved: u32,
}

impl AdsTaskAccount {
    /// Wire length of [`AdsTaskAccount`] in bytes.
    pub const LENGTH: usize = 16;

    /// Returns how many cycles the task ran.
    pub fn cycle_count(&self) -> u32 {
        self.cycle_count
    }

    /// Returns the CPU time the task used itself.
    pub fn cpu_time(&self) -> Duration {
        duration_from_100ns(self.cpu_time)
    }

    /// Returns the gross time of the task, called `nAccountBrutto` in the TwinCAT SDK.
    ///
    /// Beckhoff does not say what it adds to [`cpu_time`](Self::cpu_time), most likely
    /// interruptions. Some tasks always report `0`.
    pub fn total_time(&self) -> Duration {
        duration_from_100ns(self.total_time)
    }

    /// Returns the reserved field.
    pub fn reserved(&self) -> u32 {
        self.reserved
    }

    /// Returns the cycles and times between an `earlier` read and this one.
    ///
    /// The result is only right if no value passed the highest `u32` more than once in between.
    pub fn since(&self, earlier: &Self) -> Self {
        Self {
            cycle_count: self.cycle_count.wrapping_sub(earlier.cycle_count),
            cpu_time: self.cpu_time.wrapping_sub(earlier.cpu_time),
            total_time: self.total_time.wrapping_sub(earlier.total_time),
            reserved: self.reserved,
        }
    }

    /// Tries to parse [`AdsTaskAccount`] from a byte slice.
    pub fn try_from_slice(data: &[u8]) -> Result<Self, AdsTaskAccountError> {
        if data.len() != Self::LENGTH {
            return Err(AdsTaskAccountError::UnexpectedLength {
                expected: Self::LENGTH,
                got: data.len(),
            });
        }

        let u32_at =
            |i: usize| u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);

        Ok(Self {
            cycle_count: u32_at(0),
            cpu_time: u32_at(4),
            total_time: u32_at(8),
            reserved: u32_at(12),
        })
    }
}

impl TryFrom<&[u8]> for AdsTaskAccount {
    type Error = AdsTaskAccountError;

    fn try_from(data: &[u8]) -> Result<Self, Self::Error> {
        Self::try_from_slice(data)
    }
}

fn duration_from_100ns(ticks: u32) -> Duration {
    Duration::from_nanos(u64::from(ticks) * 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(values: [u32; 4]) -> AdsTaskAccount {
        let data: Vec<u8> = values.iter().flat_map(|n| n.to_le_bytes()).collect();
        AdsTaskAccount::try_from_slice(&data).unwrap()
    }

    #[test]
    fn decodes_all_fields() {
        let account = account([48_450, 3_411_156, 4_462_330, 7]);

        assert_eq!(account.cycle_count(), 48_450);
        assert_eq!(account.cpu_time(), Duration::from_nanos(341_115_600));
        assert_eq!(account.total_time(), Duration::from_nanos(446_233_000));
        assert_eq!(account.reserved(), 7);
    }

    #[test]
    fn since_allows_for_overflow() {
        let earlier = account([u32::MAX, u32::MAX - 9, 100, 0]);
        let later = account([4, 10, 150, 0]);

        assert_eq!(later.since(&earlier), account([5, 20, 50, 0]));
    }

    #[test]
    fn rejects_wrong_length() {
        assert_eq!(
            AdsTaskAccount::try_from_slice(&[0; 12]),
            Err(AdsTaskAccountError::UnexpectedLength {
                expected: 16,
                got: 12
            })
        );
    }
}
