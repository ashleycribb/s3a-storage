use crate::types::LAYOUT_VERSION;
use core::ops::RangeInclusive;
use s3a_core::{
    registry::{RegistryError, TileLifecycle, TileTypeDescriptor, TileTypeFlags, TileTypeRegistry},
    S3AAddon, ADDON_FOOD,
};

/// Tile type IDs allocated exclusively to the USDA Food Pack.
pub struct FoodTileType;

impl FoodTileType {
    pub const FOOD_DICT: u32 = 53;
    pub const FOOD_IDENTITY: u32 = 54;
    pub const FOOD_HOT: u32 = 55;
    pub const FOOD_FULL: u32 = 56;
    pub const FOOD_ARCHIVE: u32 = 57;
    pub const FOOD_ASSERTION: u32 = 58;
    pub const FOOD_INDEX: u32 = 59;
}

const VARIABLE_COPY: TileTypeFlags = TileTypeFlags::from_bits_truncate(
    TileTypeFlags::VARIABLE_PAYLOAD.bits() | TileTypeFlags::COPY_THROUGH_COMPACT.bits(),
);

pub static FOOD_DESCRIPTORS: &[TileTypeDescriptor] = &[
    TileTypeDescriptor {
        tile_type: FoodTileType::FOOD_DICT,
        name: "food_dict",
        owner_pack: "s3a-pack-food",
        lifecycle: TileLifecycle::Active,
        required_addon: Some(ADDON_FOOD),
        record_size: 0,
        current_layout_version: LAYOUT_VERSION,
        min_supported_layout_version: LAYOUT_VERSION,
        flags: VARIABLE_COPY,
    },
    TileTypeDescriptor {
        tile_type: FoodTileType::FOOD_IDENTITY,
        name: "food_identity",
        owner_pack: "s3a-pack-food",
        lifecycle: TileLifecycle::Active,
        required_addon: Some(ADDON_FOOD),
        record_size: 0,
        current_layout_version: LAYOUT_VERSION,
        min_supported_layout_version: LAYOUT_VERSION,
        flags: VARIABLE_COPY,
    },
    TileTypeDescriptor {
        tile_type: FoodTileType::FOOD_HOT,
        name: "food_hot",
        owner_pack: "s3a-pack-food",
        lifecycle: TileLifecycle::Active,
        required_addon: Some(ADDON_FOOD),
        record_size: 0,
        current_layout_version: LAYOUT_VERSION,
        min_supported_layout_version: LAYOUT_VERSION,
        flags: VARIABLE_COPY,
    },
    TileTypeDescriptor {
        tile_type: FoodTileType::FOOD_FULL,
        name: "food_full",
        owner_pack: "s3a-pack-food",
        lifecycle: TileLifecycle::Active,
        required_addon: Some(ADDON_FOOD),
        record_size: 0,
        current_layout_version: LAYOUT_VERSION,
        min_supported_layout_version: LAYOUT_VERSION,
        flags: VARIABLE_COPY,
    },
    TileTypeDescriptor {
        tile_type: FoodTileType::FOOD_ARCHIVE,
        name: "food_archive",
        owner_pack: "s3a-pack-food",
        lifecycle: TileLifecycle::Active,
        required_addon: Some(ADDON_FOOD),
        record_size: 0,
        current_layout_version: LAYOUT_VERSION,
        min_supported_layout_version: LAYOUT_VERSION,
        flags: VARIABLE_COPY,
    },
    TileTypeDescriptor {
        tile_type: FoodTileType::FOOD_ASSERTION,
        name: "food_assertion",
        owner_pack: "s3a-pack-food",
        lifecycle: TileLifecycle::Active,
        required_addon: Some(ADDON_FOOD),
        record_size: 0,
        current_layout_version: LAYOUT_VERSION,
        min_supported_layout_version: LAYOUT_VERSION,
        flags: VARIABLE_COPY,
    },
    TileTypeDescriptor {
        tile_type: FoodTileType::FOOD_INDEX,
        name: "food_index",
        owner_pack: "s3a-pack-food",
        lifecycle: TileLifecycle::Active,
        required_addon: Some(ADDON_FOOD),
        record_size: 0,
        current_layout_version: LAYOUT_VERSION,
        min_supported_layout_version: LAYOUT_VERSION,
        flags: VARIABLE_COPY,
    },
];

/// Registers tile types for the USDA Food Pack into a registry.
/// Identical re-registration against the standard registry is a no-op.
pub fn register_pack_types(reg: &mut TileTypeRegistry) -> Result<(), RegistryError> {
    for desc in FOOD_DESCRIPTORS {
        reg.register(desc.clone())?;
    }
    Ok(())
}

/// Domain pack implementation for USDA Food (`s3a-pack-food`).
pub struct FoodPackMeta;

impl S3AAddon for FoodPackMeta {
    fn addon_id(&self) -> u32 {
        ADDON_FOOD
    }

    fn name(&self) -> &'static str {
        "s3a-pack-food"
    }

    fn version(&self) -> &'static str {
        "0.1.0"
    }

    fn tile_range(&self) -> RangeInclusive<u32> {
        53..=59
    }

    fn descriptors(&self) -> &'static [TileTypeDescriptor] {
        FOOD_DESCRIPTORS
    }
}
