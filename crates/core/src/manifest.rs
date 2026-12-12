//! Загрузчики модов: Fabric, Quilt, Forge, NeoForge и OptiFine.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LoaderKind {
    Fabric,
    Quilt,
    Forge,
    NeoForge,
    /// Standalone OptiFine через launchwrapper.
    OptiFine,
}

impl LoaderKind {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "fabric" => Some(Self::Fabric),
            "quilt" => Some(Self::Quilt),
            "forge" => Some(Self::Forge),
            "neoforge" | "neo-forge" => Some(Self::NeoForge),
            "optifine" | "of" => Some(Self::OptiFine),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fabric => "fabric",
            Self::Quilt => "quilt",
            Self::Forge => "forge",
            Self::NeoForge => "neoforge",
            Self::OptiFine => "optifine",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Fabric => "Fabric",
            Self::Quilt => "Quilt",
            Self::Forge => "Forge",
            Self::NeoForge => "NeoForge",
            Self::OptiFine => "OptiFine",
        }
    }

    pub fn is_supported(self) -> bool {
        true
    }

    /// OptiFine standalone не является загрузчиком модов Modrinth.
    pub fn supports_mods(self) -> bool {
        !matches!(self, Self::OptiFine)
    }

    /// Совместим ли мод, собранный под `mod_loader`, с этим загрузчиком.
    pub fn accepts(self, mod_loader: &str) -> bool {
        let mod_loader = mod_loader.to_ascii_lowercase();
        match self {
            Self::Fabric => mod_loader == "fabric",
            Self::Quilt => mod_loader == "quilt" || mod_loader == "fabric",
            Self::Forge => mod_loader == "forge",
            Self::NeoForge => mod_loader == "neoforge" || mod_loader == "neo-forge",
            Self::OptiFine => mod_loader == "optifine",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PackLoader {
    #[serde(rename = "type")]
    pub kind: LoaderKind,
    pub version: String,
}
