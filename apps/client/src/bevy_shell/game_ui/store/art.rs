//! Which of the player's own pictures stands for a category or for a product the server sends
//! without a picture. A key whose picture is not certain has none here.
use super::super::parts::LocalPicture;
pub(super) use super::super::shared::store_product as product;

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
