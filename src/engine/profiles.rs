//! The static engine profiles: one row per known source port.
//!
//! Each row holds only what its engine adds to its parent — the lump
//! namespaces it reads and the capabilities it carries — so the
//! inheritance walk in [`crate::engine::Engine`] folds the whole
//! registry out of these rows. Adding a port later means adding its
//! row here beside a new [`crate::engine::Engine`] variant (and its arm
//! in [`crate::engine::Engine::profile`]), and its data files under
//! `data/engines/<name>/`.

use crate::engine::{Capability, Engine, EngineProfile};

/// The root profile every engine inherits from: the features every
/// engine shares, and the lumps every classic game carries.
pub static VANILLA: EngineProfile = EngineProfile {
    engine: Engine::Vanilla,
    label: "Vanilla",
    summary: "Any port: only features every engine shares",
    parent: None,
    namespaces: &["doom", "heretic", "strife", "hexen"],
    capabilities: &[],
};

/// `UZDoom` and compatible `ZDoom`-family ports: vanilla plus every
/// capability the registry knows, and the `ZDoom`-family namespaces.
pub static UZDOOM: EngineProfile = EngineProfile {
    engine: Engine::Uzdoom,
    label: "UZDoom",
    summary: "UZDoom and compatible ZDoom-family ports",
    parent: Some(Engine::Vanilla),
    namespaces: &["zdoom", "zdoomtranslated", "vavoom"],
    capabilities: &[
        Capability::UdmfFields,
        Capability::Slopes,
        Capability::ThreeDFloors,
        Capability::Portals,
        Capability::Polyobjects,
        Capability::DynamicLights,
        Capability::DefinitionLumps,
        Capability::Zscript,
        Capability::Acs,
        Capability::Dialogue,
        Capability::Models,
        Capability::Voxels,
        Capability::Pk3,
        Capability::Launcher,
    ],
};
