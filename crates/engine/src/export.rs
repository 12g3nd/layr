use crate::{DocumentSpec, validate_dimensions};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExportFormat {
    #[default]
    Png,
    Jpeg,
    Webp,
}

impl ExportFormat {
    pub fn matches_header(self, bytes: &[u8]) -> bool {
        match self {
            Self::Png => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
            Self::Jpeg => bytes.starts_with(&[0xff, 0xd8, 0xff]),
            Self::Webp => bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"),
        }
    }
    pub fn mime(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Webp => "image/webp",
        }
    }
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Webp => "webp",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportSettings {
    pub width: u32,
    pub height: u32,
    pub format: ExportFormat,
    pub quality: u8,
    pub matte: [u8; 3],
}

impl ExportSettings {
    pub fn validate(self) -> Result<(), String> {
        validate_dimensions(self.width, self.height)?;
        if !(1..=100).contains(&self.quality) {
            return Err("Choose a quality between 1 and 100.".into());
        }
        Ok(())
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub enum ExportRequest {
    Render {
        document: DocumentSpec,
        settings: ExportSettings,
    },
    SvgDecoded,
    SvgError(String),
}

#[derive(Debug, Serialize, Deserialize)]
pub enum ExportEvent {
    Boot,
    Progress { percent: u8, stage: String },
    DecodeSvg { width: u32, height: u32 },
    Finished,
    Error(String),
}
