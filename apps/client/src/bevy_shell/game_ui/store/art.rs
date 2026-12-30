//! Which of the player's own pictures stands for a category or for a product the server sends
//! without a picture. A key whose picture is not certain has none here.
use super::super::parts::{LocalPicture, Picture};

pub(super) const FOLDED: LocalPicture = arrow("images/icon-arrow7x7-down.png");
pub(super) const CHOSEN: LocalPicture = arrow("images/icon-arrow7x7-right.png");
const fn arrow(file: &'static str) -> LocalPicture {
    LocalPicture::whole(file, 7, 7)
}

/// The symbol at the left end of a category's button; `key` is `consumables.blessings`.
pub(super) fn category(key: &str) -> Option<LocalPicture> {
    let file = match key.rsplit('.').next().unwrap_or(key) {
        "featured" => "images/icon-store-home.png",
        "beds" => "store/Category_Beds.png",
        "blessings" => "store/Category_Blessings.png",
        "boosts" => "store/Category_Boosts.png",
        "bundles" => "store/Category_Bundles.png",
        "casks" => "store/Category_Casks.png",
        "consumables" => "store/Category_Consumables.png",
        "convenience" => "store/Category_Convenience.png",
        "cosmetics" => "store/Category_Cosmetics.png",
        "exercise-weapons" => "store/Category_ExerciseWeapons.png",
        "extra-services" => "store/Category_ExtraServices.png",
        "extras" => "store/Category_Extras.png",
        "furniture" => "store/Category_Furniture.png",
        "house-decorations" => "store/Category_HouseDecorations.png",
        "house-tools" => "store/Category_HouseTools.png",
        "house-upgrades" => "store/Category_Houseupgrades.png",
        "kegs" => "store/Category_Kegs.png",
        "mounts" => "store/Category_Mounts.png",
        "outfits" => "store/Category_Outfits.png",
        "potions" => "store/Category_Potions.png",
        "premium-time" => "store/Category_PremiumTime.png",
        "runes" => "store/Category_Runes.png",
        _ => return None,
    };
    Some(LocalPicture::whole(file, 13, 13))
}

/// The picture of a service; without the file the unknown one stays.
pub(in crate::bevy_shell::game_ui) fn product(offer: &str) -> Picture {
    let file = match offer {
        "store:character-name-change" => "store/Product_CharacterNameChange.png",
        "store:main-character-change" => "store/Product_MainCharacterChange.png",
        "store:temple-teleport" => "store/Product_Transportation_TempleTeleport.png",
        "store:permanent-prey-slot" => "store/Product_UsefulThings_PermanentPreySlot.png",
        "store:blessings:all-regular-1" | "store:blessings:all-regular-5" => {
            "store/Product_Blessing_AllPvE.png"
        }
        "store:blessings:twist-of-fate-5" => "store/Product_Blessing_Fate.png",
        _ => match offer.strip_prefix("store:blessing:") {
            Some("twist_of_fate") => "store/Product_Blessing_Fate.png",
            Some("the_wisdom_of_solitude") => "store/Product_Blessing_Solitude.png",
            Some("the_spark_of_the_phoenix") => "store/Product_Blessing_Phoenix.png",
            Some("the_fire_of_the_suns") => "store/Product_Blessing_Suns.png",
            Some("the_spiritual_shielding") => "store/Product_Blessing_Shielding.png",
            Some("the_embrace_of_tibia") => "store/Product_Blessing_Tibia.png",
            Some("heart_of_the_mountain") => "store/Product_Blessing_HeartOfTheMountain.png",
            Some("blood_of_the_mountain") => "store/Product_Blessing_BloodOfTheMountain.png",
            _ => return Picture::Unknown,
        },
    };
    Picture::Local(
        LocalPicture::whole(file, 64, 64),
        Box::new(Picture::Unknown),
    )
}
