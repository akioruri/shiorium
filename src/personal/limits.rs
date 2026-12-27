//! Per-request budgets. Two simultaneous conversions may each use this quota.
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::env;

const MIB: usize = 1024 * 1024;
#[derive(Clone, Copy, Serialize)]
pub(super) struct Limits {
    pub upload: usize,
    pub editor: usize,
    pub text: usize,
    pub archive: usize,
    pub pages: usize,
    pub temp: usize,
}
impl Limits {
    pub fn load() -> Result<Self> {
        Self::configured(|s| env::var(s).ok())
    }
    fn configured(read: impl Fn(&str) -> Option<String>) -> Result<Self> {
        let number = |name: &str, default: usize, max: usize| -> Result<usize> {
            let n = read(name)
                .map(|s| s.parse::<usize>())
                .transpose()
                .with_context(|| format!("invalid {name}"))?
                .unwrap_or(default);
            ensure!((1..=max).contains(&n), "{name} must be between 1 and {max}");
            Ok(n)
        };
        let temp = number("SHIORIUM_TEMP_MIB", 1024, 65536)? * MIB;
        let upload = (number("SHIORIUM_UPLOAD_MIB", 256, 16384)? * MIB).min(temp);
        Ok(Self {
            upload,
            temp,
            editor: number("SHIORIUM_EDITOR_MIB", 16, 512)? * MIB,
            text: number("SHIORIUM_TEXT_MIB", 32, 512)? * MIB,
            archive: number("SHIORIUM_ARCHIVE_MIB", 512, 16384)? * MIB,
            pages: number("SHIORIUM_MAX_PAGES", 500, 50000)?,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn invalid_or_excessive_limits_are_rejected() {
        let limits = Limits::configured(|_| None).unwrap();
        assert_eq!(limits.editor, 16 * MIB);
        assert_eq!(limits.pages, 500);
        for bad in ["0", "-1", "99999999999", "none"] {
            assert!(Limits::configured(|_| Some(bad.to_owned())).is_err());
        }
        let small =
            Limits::configured(|s| (s == "SHIORIUM_TEMP_MIB").then(|| "2".to_string())).unwrap();
        assert_eq!(small.upload, 2 * MIB);
    }
}
