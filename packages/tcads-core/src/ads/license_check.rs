use super::Guid;
use super::error::AdsLicenseCheckError;
use super::filetime::WindowsFileTime;
use super::license_online_info::AdsLicenseStatus;

/// The answer to a [`LICENSE_CHECK`](super::IndexGroup::LICENSE_CHECK) request for a license that is
/// installed.
///
/// # Wire Format
///
/// | Offset | Size | Field         |
/// |--------|------|---------------|
/// | 0      | 16   | `license_id`  |
/// | 16     | 8    | `expire_time` |
/// | 24     | 4    | `status`      |
/// | 28     | 4    | `count`       |
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq, Hash)]
pub struct AdsLicenseCheck {
    license_id: Guid,
    expire_time: Option<WindowsFileTime>,
    status: AdsLicenseStatus,
    count: u32,
}

impl AdsLicenseCheck {
    /// Wire length of an [`AdsLicenseCheck`] in bytes.
    pub const LENGTH: usize = 32;

    /// Returns the license identifier, in wire byte order.
    pub fn license_id(&self) -> &Guid {
        &self.license_id
    }

    /// Returns the license's expiry time, or `None` if it does not expire.
    ///
    /// A negative time is read as `None`, like in
    /// [`AdsLicenseOnlineInfo::expire_time`](super::AdsLicenseOnlineInfo::expire_time).
    pub fn expire_time(&self) -> Option<WindowsFileTime> {
        self.expire_time
    }

    /// Returns the license's validity status.
    pub fn status(&self) -> AdsLicenseStatus {
        self.status
    }

    /// Returns `true` if the license can be used, including as a trial.
    ///
    /// The status is a Windows `HRESULT`, in which the highest bit marks a failure.
    pub fn is_valid(&self) -> bool {
        u32::from(self.status) & 0x8000_0000 == 0
    }

    /// Returns the license count. `0` conventionally means a per-CPU license rather than a
    /// fixed instance count.
    pub fn count(&self) -> u32 {
        self.count
    }

    /// Tries to parse an [`AdsLicenseCheck`] from a byte slice.
    pub fn try_from_slice(data: &[u8]) -> Result<Self, AdsLicenseCheckError> {
        let data: &[u8; Self::LENGTH] =
            data.try_into()
                .map_err(|_| AdsLicenseCheckError::UnexpectedLength {
                    expected: Self::LENGTH,
                    got: data.len(),
                })?;

        let u32_at =
            |i: usize| u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);
        let raw_expire = i64::from_le_bytes(data[16..24].try_into().unwrap());

        Ok(Self {
            license_id: Guid::new(data[0..16].try_into().unwrap()),
            expire_time: u64::try_from(raw_expire)
                .ok()
                .map(WindowsFileTime::from_raw),
            status: u32_at(24).into(),
            count: u32_at(28),
        })
    }
}

impl TryFrom<&[u8]> for AdsLicenseCheck {
    type Error = AdsLicenseCheckError;

    fn try_from(data: &[u8]) -> Result<Self, Self::Error> {
        Self::try_from_slice(data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(expire: i64, status: u32) -> Vec<u8> {
        let mut data = vec![0xAB; 16];
        data.extend_from_slice(&expire.to_le_bytes());
        data.extend_from_slice(&status.to_le_bytes());
        data.extend_from_slice(&5u32.to_le_bytes());
        data
    }

    #[test]
    fn decodes_all_fields() {
        let check = AdsLicenseCheck::try_from_slice(&sample(1_000, 596)).unwrap();

        assert_eq!(check.license_id().as_bytes(), &[0xAB; 16]);
        assert_eq!(check.expire_time(), Some(WindowsFileTime::from_raw(1_000)));
        assert_eq!(check.status(), AdsLicenseStatus::ValidTrial);
        assert!(check.is_valid());
        assert_eq!(check.count(), 5);
    }

    #[test]
    fn no_expiry_and_failed_status() {
        let check = AdsLicenseCheck::try_from_slice(&sample(-1, 0x9811_0725)).unwrap();
        assert_eq!(check.expire_time(), None);
        assert!(!check.is_valid());
    }

    #[test]
    fn rejects_wrong_length() {
        assert_eq!(
            AdsLicenseCheck::try_from_slice(&[0; 28]),
            Err(AdsLicenseCheckError::UnexpectedLength {
                expected: 32,
                got: 28
            })
        );
    }
}
