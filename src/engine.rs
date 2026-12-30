//! Engine registry: the source-port profiles every port-specific feature
//! routes through.
//!
//! Cyberdemon supports features only some source ports have — `UZDoom`
//! (the GZDoom successor) first and other ports later — so nothing
//! port-specific is ever written into a tool: every such feature is a
//! [`Capability`] that an [`Engine`] profile carries. [`Engine::profile`]
//! reads the static rows in [`profiles`]; each row holds only what its
//! engine adds to its parent, and [`Engine::lineage`] turns that
//! inheritance into the chain [`Engine::supports`],
//! [`Engine::capabilities`] and [`Engine::reads_namespace`] walk. This
//! module is pure: no tool, no session change, no archive I/O.
//!
//! Adding a port later means exactly three things: one new [`Engine`]
//! variant, one new profile in [`profiles`] (beside its arm in
//! [`Engine::profile`]), and its data files under `data/engines/<name>/`.
//! Tools keep asking [`Engine::supports`] and never name a port.
//!
//! [`fields`] is the first thing those data files carry: the typed `UDMF`
//! field schema per engine and element kind, loaded from
//! `data/engines/<name>/fields_*.tsv` the way [`crate::defs::registry`]
//! loads its definition tables.

pub mod fields;
pub mod profiles;

use alloc::vec::Vec;

use serde::Serialize;

use crate::named::Named;

/// The source ports this server knows about.
///
/// Every port-specific feature is a [`Capability`] a profile carries;
/// [`Engine::supports`] answers whether an engine has one, walking the
/// [`Engine::lineage`] its profile inherits. [`Engine::Vanilla`] is the
/// [`Default`]: a session that has named no port builds for it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Engine {
    /// Any port: only the features every engine shares.
    #[default]
    Vanilla,
    /// `UZDoom` and compatible `ZDoom`-family ports.
    Uzdoom,
}

impl Named for Engine {
    /// Every engine, in registry order.
    const ALL: &'static [Self] = &[Self::Vanilla, Self::Uzdoom];

    #[inline]
    fn name(self) -> &'static str {
        match self {
            Self::Vanilla => "vanilla",
            Self::Uzdoom => "uzdoom",
        }
    }
}

/// A feature only some source ports carry.
///
/// A profile lists the capabilities it adds to its parent (see
/// [`EngineProfile`]); [`Engine::supports`] folds the whole chain, and
/// the wire names are the `snake_case` spellings of the variants.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    /// `UDMF` map fields beyond the binary block.
    UdmfFields,
    /// Sloped floors and ceilings.
    Slopes,
    /// Floors and ceilings at heights other than the sector planes.
    ThreeDFloors,
    /// Portals carrying a view through a line.
    Portals,
    /// Polyobjects: 3D model objects standing in for thing sprites.
    Polyobjects,
    /// Dynamic lights that move with things.
    DynamicLights,
    /// Definition lumps like `DECORATE`, `ZScript` and `MAPINFO`.
    DefinitionLumps,
    /// The `ZScript` scripting and class system.
    Zscript,
    /// `ACS` scripted specials.
    Acs,
    /// The dialogue system.
    Dialogue,
    /// 3D models for things and items.
    Models,
    /// Voxel models.
    Voxels,
    /// `PK3` zip archives in the resource path.
    Pk3,
    /// Launcher and menu features.
    Launcher,
}

impl Named for Capability {
    /// Every capability, in registry order.
    const ALL: &'static [Self] = &[
        Self::UdmfFields,
        Self::Slopes,
        Self::ThreeDFloors,
        Self::Portals,
        Self::Polyobjects,
        Self::DynamicLights,
        Self::DefinitionLumps,
        Self::Zscript,
        Self::Acs,
        Self::Dialogue,
        Self::Models,
        Self::Voxels,
        Self::Pk3,
        Self::Launcher,
    ];

    #[inline]
    fn name(self) -> &'static str {
        match self {
            Self::UdmfFields => "udmf_fields",
            Self::Slopes => "slopes",
            Self::ThreeDFloors => "three_d_floors",
            Self::Portals => "portals",
            Self::Polyobjects => "polyobjects",
            Self::DynamicLights => "dynamic_lights",
            Self::DefinitionLumps => "definition_lumps",
            Self::Zscript => "zscript",
            Self::Acs => "acs",
            Self::Dialogue => "dialogue",
            Self::Models => "models",
            Self::Voxels => "voxels",
            Self::Pk3 => "pk3",
            Self::Launcher => "launcher",
        }
    }
}

/// One source port's profile: what its engine adds to its parent.
///
/// The rows live in [`profiles`]; [`Engine::lineage`] folds the
/// inheritance chain and [`Engine::supports`] and
/// [`Engine::reads_namespace`] answer off it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EngineProfile {
    /// The engine this profile describes.
    pub engine: Engine,
    /// The engine's human-readable name.
    pub label: &'static str,
    /// What this engine is, in one line.
    pub summary: &'static str,
    /// The engine this profile inherits from, `None` at the root.
    pub parent: Option<Engine>,
    /// The lump namespaces this profile adds to its parent's, read
    /// ASCII-case-insensitively by [`Engine::reads_namespace`].
    pub namespaces: &'static [&'static str],
    /// The capabilities this profile adds on top of its parent's.
    pub capabilities: &'static [Capability],
}

impl Engine {
    /// The static profile of this engine: [`profiles::VANILLA`] for
    /// [`Engine::Vanilla`], [`profiles::UZDOOM`] for [`Engine::Uzdoom`].
    #[must_use]
    #[inline]
    pub const fn profile(self) -> &'static EngineProfile {
        match self {
            Self::Vanilla => &profiles::VANILLA,
            Self::Uzdoom => &profiles::UZDOOM,
        }
    }

    /// The engine's human-readable name, from its profile.
    #[must_use]
    #[inline]
    pub const fn label(self) -> &'static str {
        self.profile().label
    }

    /// This engine and its ancestors, itself first, then each profile's
    /// parent in turn.
    ///
    /// The walk stops at the first engine it has already visited, so a
    /// bad profile table — a cycle, or a profile naming itself — can
    /// never loop.
    #[must_use]
    #[inline]
    pub fn lineage(self) -> Vec<Self> {
        chain_from(self, Self::parent)
    }

    /// Whether this engine carries `capability`, its ancestors'
    /// capabilities included.
    #[must_use]
    #[inline]
    pub fn supports(self, capability: Capability) -> bool {
        self.lineage()
            .iter()
            .any(|engine| engine.profile().capabilities.contains(&capability))
    }

    /// Every capability this engine carries, its ancestors' included,
    /// in `Capability::ALL` order.
    #[must_use]
    #[inline]
    pub fn capabilities(self) -> Vec<Capability> {
        let lineage = self.lineage();
        Capability::ALL
            .iter()
            .copied()
            .filter(|capability| {
                lineage
                    .iter()
                    .any(|engine| engine.profile().capabilities.contains(capability))
            })
            .collect()
    }

    /// Whether this engine reads lumps from `namespace`, matched
    /// ASCII-case-insensitively, its ancestors' namespaces included.
    #[must_use]
    #[inline]
    pub fn reads_namespace(self, namespace: &str) -> bool {
        self.lineage().iter().any(|engine| {
            engine
                .profile()
                .namespaces
                .iter()
                .any(|owned| owned.eq_ignore_ascii_case(namespace))
        })
    }

    /// The engine this engine's profile inherits from, `None` at the
    /// root: the parent lookup [`Engine::lineage`] walks.
    const fn parent(self) -> Option<Self> {
        self.profile().parent
    }
}

/// The ancestor chain from `start`, itself first, stopping at the first
/// engine `parent_of` sends the walk back to: a profile table with a
/// cycle can never loop.
fn chain_from(start: Engine, parent_of: fn(Engine) -> Option<Engine>) -> Vec<Engine> {
    let mut chain = Vec::new();
    let mut current = start;
    while !chain.contains(&current) {
        chain.push(current);
        match parent_of(current) {
            Some(parent) => current = parent,
            None => break,
        }
    }
    chain
}

/// Every engine carrying `capability`, in `Engine::ALL` order.
#[must_use]
#[inline]
pub fn engines_with(capability: Capability) -> Vec<Engine> {
    Engine::ALL
        .iter()
        .copied()
        .filter(|&engine| engine.supports(capability))
        .collect()
}

#[cfg(test)]
mod tests;
