//! Exact definition pins captured from published and reviewed quest catalogues.
use super::{NpcDefinitionPredecessor, QuestStateCatalogue};

type DefinitionHash = [u8; 32];

pub(super) const fn hash(hex: &[u8; 64]) -> DefinitionHash {
    const fn digit(byte: u8) -> u8 {
        if byte.is_ascii_digit() {
            byte - b'0'
        } else {
            byte - b'a' + 10
        }
    }
    let mut output = [0; 32];
    let mut index = 0;
    while index < output.len() {
        output[index] = digit(hex[2 * index]) * 16 + digit(hex[2 * index + 1]);
        index += 1;
    }
    output
}

const GRAVE_DANGER_PRE_ZELOS: DefinitionHash =
    hash(b"9f3e5b1cb514d0aa4c8b475fd041fc61910791a53da2ce3ebd1cc80c9d31d2ab");

// Measured from the canonical loader with and without the four Ancient Feud clocks.
pub(super) const GRIMVALE_PRE_ANCIENT_FEUD: DefinitionHash =
    hash(b"76292da59bfc706d8cf0d82b909ac5e24b10fa8a8bc75df864bf324b8767e11c");
const GRIMVALE_ANCIENT_FEUD: DefinitionHash =
    hash(b"d5d2674b5443b88874c4b864bc012815adc5ef6d89d99da93f00e72dc63525cd");
const GRIMVALE_INVESTIGATION_UNIT: DefinitionHash =
    hash(b"ec073be1d536c213bf81c914202b663a7f862ae7f78316fd97053173e3127823");
const GRIMVALE_SHAMAN_TREASURE_PIN: DefinitionHash =
    hash(b"a12ba535924a59362bc81815385cc2164cd29b0a666f71c94340ff98a5a3970d");

// q115 train 3 changes these two quests' gameplay on top of origin/staging (the
// Replica gate entry clock; the four Ancient Feud room clocks and entries). Measured
// with quest_definition_hashes on the train merged with origin/staging 1ba2acf1cc.
const FORGOTTEN_KNOWLEDGE_Q115_TRAIN: DefinitionHash =
    hash(b"6fab101ececa5d8f2672f1cb05dcf595c9d56d2795e6fcd12f10205ad09a7395");
const GRIMVALE_Q115_TRAIN: DefinitionHash =
    hash(b"a0c4905807edd2e05a53a4c0b8df9cf95a29998f8019c55ac861477612c12787");

const PUBLISHED_GRAVE_DANGER_LIVE: DefinitionHash =
    hash(b"286f3e0a4fdaff0ae2a14494889fe2d3492c5bbd4d8668a4f9b2cdaa48e37e7e");

const HERO_OF_RATHLETON_PRE_NPC: DefinitionHash =
    hash(b"cab96523f101dda9dea22ea0b0c6b3a88054c5c5f71949e5f93f205fac1495f6");
const HERO_OF_RATHLETON_BEFORE_REWARD_CORRECTION: DefinitionHash =
    hash(b"a124f146976b28bfedba9bf73d43e425fed9267ba60e7c23a523faba0bd11b38");
const HERO_OF_RATHLETON_WITH_CORRECT_REWARD: DefinitionHash =
    hash(b"29ad7080dc98161483e8a68130dfc5b3ca8178e4f5ec3b631f87d5d584fb1414");
// q115 Hero of Rathleton shared trials after the corrected reward, measured on
// the q115 integration with the merged definition shards.
const HERO_OF_RATHLETON_SHARED_TRIALS: DefinitionHash =
    hash(b"0ba7b36bde5611b04e7c98ddacb31c03b6968c4978c715a540e20485d695fa20");
const OUTFITS_BEFORE_SHAMAN_ADDONS: DefinitionHash =
    hash(b"a9f70bb9fb2d498c4b82ff905d5b51dc774eb99e51d4701d651971dc15fb5831");
// q115 Druid Griffinclaw (16fbd31e55) adds one world transition to the Dream Warden
// definition; measured with quest_definition_hashes on train 3 merged with origin/staging.
const OUTFITS_WITH_DRUID_GRIFFINCLAW: DefinitionHash =
    hash(b"f0b4cbc2acec82d985f26f7ce7da2cca5bd2cb2f28d6417fafef368a7b3d175d");
// The Dream Warden commission makes Eruaran's two hand-ins addon-only (q115).
const OUTFITS_WITH_DREAM_WARDEN: DefinitionHash =
    hash(b"b40b78f096d27ee064e94f40deee6290329842462c7ce42266dc5cc0bfb04c70");

const TROLL_SABOTAGE_PRE_NPC: DefinitionHash =
    hash(b"f20fac3b939f0dbc0553079fd2894eb82c2e098e82944370cfecf0c150c49d96");

// A canonical citation can change when a different quest in its definition shard is
// edited. For these exact citation-only refreshes, keep the published save identity.
const CITATION_REFRESHES: &[(&str, &[DefinitionHash], DefinitionHash)] = &[
    // 7b refreshed the canonical definition shards in unchanged World and death plans.
    (
        "oteryn:quest.ferumbras_ascension_quest",
        &[
            hash(b"cfbe0f34f479cd65636e04cb2b29c1c9b5d27500ea7a4d9c4100761ae3fbfa18"),
            hash(b"272ccd80e302af88d734beafbca9cc7542e8cf3473445e6ea8ded8d38c5f5bac"),
            hash(b"3c670d06dc45c7ccceaeae4089dcd276a4e2c3cd2dfe55481cb17a376db8f865"),
            hash(b"9ad8f0f7619b12fd88a12b9267f4b5a656d78cb4856507e14c48226dd2187d6c"),
            // q115 train 1: only the death- and World-plan keys differ from origin/staging.
            hash(b"bf49c963b23509910fc4225623acd4ce058eb9776437278aa2805f496d67cb3e"),
            // q115 train 2: only the death- and World-plan keys differ from origin/staging.
            hash(b"50f5dd225af00ec969afbfd221096c8f0b94b44f70252afbf9075f387bd8ee5d"),
            // q115 train 3 merge: only transition keys differ from origin/staging.
            hash(b"93073b3c17f71ea179535ab32cb44a272fc20a5bb89d46d5f6755943a728c6d0"),
        ],
        hash(b"e612ad0f379b601b86b10d7c2b46d8e8ac7ce64c828cc12c5e4d686b9bf49620"),
    ),
    // Q115 integration 4 refreshed the definition-shard citations only.
    (
        "oteryn:quest.forgotten_knowledge_quest",
        &[
            hash(b"b1a966f9ae09ca969efbc2da137983d69411225a6db1f279a3c3ee33115ba263"),
            hash(b"6c811f379874a0f81d7a4a8174c697f1f8b0b1aa64fe23edb3aac3c92cacafb0"),
            hash(b"c3bca2b4b5c815550fa5f1e70b5d66f00743ac35803c75240b0ee8e436702687"),
            // q115 train 1: only the death-plan keys differ from origin/staging.
            hash(b"af1dcbc45e7982a55bc0018a79207cbde9be0f42ec84a835e50b252b2baa22a9"),
            // q115 train 2: only the death-plan keys differ from origin/staging.
            hash(b"2e154227769b8f341846ce49d2021a1c456992008890f70ec3b182827fb7a393"),
        ],
        hash(b"574ac9da5dbd660644de67c2c22bd2c21e4314612322b3b2c1c4e942878bbd3d"),
    ),
    (
        "oteryn:quest.forgotten_knowledge_quest",
        &[hash(
            b"0c69e186ec786f3ac69f39b5946d86e9817b4271cf993be0d00e0cfc11013c28",
        )],
        hash(b"2c3b037dd13d724ea7b0371afc5756318c94d91285bfc6620aa710bb3005899f"),
    ),
    (
        "oteryn:quest.formogar_mine_hoist",
        &[
            hash(b"ff6592b450f3109f26b747d2eb5716504b4e9c7ccc01ebe86a3b219e9f2aecd1"),
            hash(b"355bdcdf426cb8dc590f292aaed1ff131fc3b4067b5d5395b1971a040374fa92"),
            hash(b"900ea0e4e83b0211f72c3cd8f57ae182d65f0c7fa4a6e30fc6f06a22896234aa"),
            hash(b"5d05f60181e75b80a61b79da0d8c5a1c657afc6afea35b9c50bacaa67a8fb1ab"),
            // q115 train 1: only the death- and World-plan keys differ from origin/staging.
            hash(b"5604e214ff7f4b92d756430574de7683f2d8728a22d5ec7180d75db4611e177e"),
            // q115 train 2: only the World-plan keys differ from origin/staging.
            hash(b"f42e2d9359b759366ed477171e9a5d07ffe1ef56f1726342f322c6df9ea09b15"),
        ],
        hash(b"17d1d5c6239e5a9b23e4fdaa6ee89231368e507ced80608c055b9f66ede55ebb"),
    ),
    (
        "oteryn:quest.giant_smithhammer_quest",
        &[
            hash(b"e39d95544d44880af493fb7011a1a6f581d157232be7973057dcde3949ef4f97"),
            hash(b"f7c9ead503e7a464821fd981fd0bcb0f0aeb4f9a689294e0ce43897d2603b324"),
            hash(b"43a06bd63dbbe32e381544587e33bb480df4999c94133f587795490995dffd92"),
            hash(b"34c98baa60a3797d6ed17c1bbd230d245b678d30b93ca76dee816f1b8ccbab91"),
            // q115 train 1: only the death- and World-plan keys differ from origin/staging.
            hash(b"4dfc0ae4de98ecff6ed0590369e5f201dd451e38d2478f701eb6339e0b107837"),
            // q115 train 2: only the death- and World-plan keys differ from origin/staging.
            hash(b"7722c58c86e49bc2f8248d3d7a1fcba2ea96a4be2350335948cbacb5e2aa723f"),
        ],
        hash(b"4242553063eec3ce16dd533c848c3f6a5cd716943b713c53a713ff42d8c80ce1"),
    ),
    (
        "oteryn:quest.goblin_merchant_quest",
        &[
            hash(b"87a062b9d364b343b206b5ed38e835aeba5ceb0f0e030576ec61a7cbf639ad6a"),
            hash(b"51b1253e7cc279db9a89812d74eb806e90146d071afc4644b032a370d40dddd5"),
            hash(b"09f8d16572a87bbcc2d58e1a1a08105a97684a12c407b255b90608c238799bbb"),
            hash(b"858afd81873881aa83e88779588b218e60b2a54acf43878b1a1365f1302b25aa"),
            // q115 train 1: only the death- and World-plan keys differ from origin/staging.
            hash(b"5ecaf1091364bbf67eb7033ac927e6390d3f0abd73e15fddd1a9c3c1bb0fbf26"),
            // q115 train 2: only the death-plan keys differ from origin/staging.
            hash(b"b4bcb1e51dfc62f1fa055882323d4f0ae47a74bd3e4593a56cd74d7c68802012"),
        ],
        hash(b"52f34079861497c5687b92fc1b02cc48bfd5072af466ca308c112c946c25f81f"),
    ),
    (
        "oteryn:quest.grave_danger_quest",
        &[
            hash(b"784168195dd16ec7cd1007cb17ce8362cfaec1fd0bc37737e3a6c6e2eae6c27d"),
            hash(b"29d5cc7c724d01a636aa289a37c0806398d75789f606317331c11a2a0a8c2d2a"),
            hash(b"58800c6c1cc9891f103021b03c0cc7b53f92737e242575eb51a4941769de98a3"),
            hash(b"000531ecb7b5b406f4bed2de2262f8d42a785061401ed1ab05931f0e8e53d8d2"),
            // q115 train 1: only the death- and World-plan keys differ from origin/staging.
            hash(b"4314663038632105b2b8a5d4030131e877a2b42c8b605f1e2283e71fc2a919a1"),
            // q115 train 2: only the death-plan keys differ from origin/staging.
            hash(b"5421119d282b056665c0ef7254234abcaf904ddf5d88c16b1fbc27d7581abcda"),
            // q115 train 3 merge: only transition keys differ from origin/staging.
            hash(b"071e6bce11d7e95a49941d17d19face20d061449936f79d30f08b71bef507cb0"),
        ],
        hash(b"d1cdf6655a94744e239e485b9051f8e7d073be20d228a64e2fd1e19eda40840a"),
    ),
    (
        "oteryn:quest.grave_danger_quest",
        &[hash(
            b"63810fbc7b8de4d1f7c62d775c969c01d60cd158ff60544ce1ff346443ee222c",
        )],
        GRAVE_DANGER_PRE_ZELOS,
    ),
    (
        "oteryn:quest.grimvale_quest",
        &[
            hash(b"11eb9d299865b29402a774cf752b6dcadd66db2b04df9539457c9ea55c9c65fa"),
            hash(b"206370266fb71a337a2229620fc9fd574f63b24b9e858c660902449f6ba798c7"),
            hash(b"e3c19cd660ecfde50339b79d314fcb56e80317a5f676e0455baeb4d85590ab3c"),
            hash(b"fec10e5f8cf889a9a22a3f451e1a6c5afa0cec3a8db5dba04ece2faf4b34c777"),
            // q115 train 1: only the death- and World-plan keys differ from origin/staging.
            hash(b"eac303eea0e5502fa4c68bf67b4411a6f52fe56d7cac2558c6f23a95533379ac"),
            // q115 train 2: only the death-plan keys differ from origin/staging.
            hash(b"6fc231609bc5b0d3d6d7ff383411443980f4127adaf9a4d1ebe68e473cc5d847"),
        ],
        hash(b"a12ba535924a59362bc81815385cc2164cd29b0a666f71c94340ff98a5a3970d"),
    ),
    (
        "oteryn:quest.heart_of_destruction_quest",
        &[
            hash(b"d4edc7d6010986c505e3a5cbe11596ebe3cf60a962abc2bafdcb27508fd3898e"),
            hash(b"0cce3357a366347805acca38c283ccd99dfe3932f9dfdc80e9920890b7304d18"),
            hash(b"6197fa7ac0c7733081bf8331eba26147138505951cd15b80b696322b7b13ed00"),
            hash(b"6cb5480722843eab1d93c8e72156da877dec3bfbbdb7da599facff4a09a27efe"),
            // q115 train 1: only the death- and World-plan keys differ from origin/staging.
            hash(b"af3221dbca0ea8a84d1ee79772e71d9cd511d3e456e374a304569638f31495a4"),
            // q115 train 2: only the death-plan keys differ from origin/staging.
            hash(b"5c828c265d79f25ccec797673abd210209f1530223cd9ca3b303ceb54630d67e"),
        ],
        hash(b"4d4d919cff9c211b7996f838cf149b5ce8ea2437509eb323b65eaf8535d3cb5f"),
    ),
    // q115 train 1 changed only the death-plan keys of the shared-trials definition
    // measured at 74bb1e548c (q115 integration 6).
    (
        "oteryn:quest.hero_of_rathleton_quest",
        &[
            hash(b"34e7d8f9e0a86cd77b71f3f7d813cabef3700aebb7511cf731e2d1c9c52739eb"),
            // q115 train 2: only the death- and World-plan keys differ from origin/staging.
            hash(b"bfe401dcee24b5e8e8847585bc0461c51718f2aa5ab5b9eb1b9004e263892bff"),
            // q115 train 3 merge: only transition keys differ from origin/staging.
            hash(b"ecb9338d1c6c153775b10b95653eec5911b5980b5ce8d9ac6d2e1e5aa788774a"),
        ],
        HERO_OF_RATHLETON_SHARED_TRIALS,
    ),
    // Q115 integration 4 refreshed the definition-shard citations only.
    (
        "oteryn:quest.hero_of_rathleton_quest",
        &[
            hash(b"979ae3d14c0e4c14984d86a5ddebea548422bdf9cb17d52cd0426f0b63157110"),
            hash(b"f6b6c061851356819227a4cd2b9f3f2588725ea0d0dc8a3e004829d81ebd498d"),
        ],
        HERO_OF_RATHLETON_WITH_CORRECT_REWARD,
    ),
    (
        "oteryn:quest.hero_of_rathleton_quest",
        &[hash(
            b"3cf3eecbf26c1bd552d8bd24499ab1f044a87533da7fd017dc345f440911e63b",
        )],
        hash(b"a124f146976b28bfedba9bf73d43e425fed9267ba60e7c23a523faba0bd11b38"),
    ),
    (
        "oteryn:quest.hero_of_rathleton_quest",
        &[hash(
            b"bc71c65afaa505bbb8ca100d48dc12bab970190172e04e3a11c8620f9b8870a5",
        )],
        HERO_OF_RATHLETON_PRE_NPC,
    ),
    (
        "oteryn:quest.hidden_threats_quest",
        &[
            hash(b"f6ac5ee5cc728e9d470d405b4ff0bb13cddf40105dca8726058804139bd4bc77"),
            hash(b"aea74102c7278131275c952b2e7ed67495f4d83395d9211f752cda7d300d2376"),
            hash(b"440f58de2ca03baccc19499251ea2d3e839a03561231500cc12d59a9e2cf9943"),
            hash(b"85386baf62ffdf3f4703c92c33bc67b7dd8cd78fb26ee8a32f0b6d16da37fd5c"),
            // q115 train 1: only the death- and World-plan keys differ from origin/staging.
            hash(b"f97f67d964e838416486d9f70ffd16465175012df94b041677cc49d2dc66149c"),
            // q115 train 2: only the death- and World-plan keys differ from origin/staging.
            hash(b"3d1418c5bb2a3cd043907db1b65ab1839d5037a6967cb9eda783f133ae33db05"),
        ],
        hash(b"0863383d44e7c74131f8d5424156f50df17a5ceb675eeb1be02218b288ebeadc"),
    ),
    (
        "oteryn:quest.hydra_egg_quest",
        &[
            hash(b"15c20041a1cc64224322050b8af47c6eb623d682897a6fc8c18224bb9da17035"),
            hash(b"a9a43d36d614eabb51afada546e9969048b0bdee74038f643247f99ea0ae6205"),
            hash(b"2fd51ac2940b311c1de80ee6b22d25ffb3d8cf47e477741a100318605cb3dfc7"),
            hash(b"33e4204c86e90de6ca44586e2f57cc5ff12ff04a81aa7727a5a216bac49896af"),
            // q115 train 1: only the death- and World-plan keys differ from origin/staging.
            hash(b"10892f37ce05b8b173cd2c1895a8f7b8b6aacfdbdc3be2aa4f61d4a43f3b2b7e"),
            // q115 train 2: only the death- and World-plan keys differ from origin/staging.
            hash(b"6068359459abe295e1528ce1bceb52ef41731c30af3cf3022c27a9c89cd07a99"),
            // q115 train 3 merge: only transition keys differ from origin/staging.
            hash(b"dd0acc44977884c301cff630e0faba708b5d28b95da59bf2e7e1c412d4c6ce8f"),
        ],
        hash(b"ae002be99d3196b93a23087bd929766e6160482da9fc3f36e054d91e5acc32e6"),
    ),
    (
        "oteryn:quest.factions",
        &[hash(
            b"443998012475d3e1daf6d0f0decc60f51d56fc03408583c6fd5c4927f86f5106",
        )],
        hash(b"16a0ebe1810d54cdaa467424e4e3f0ab02fa4a4b8a728d7aea33706c9957d738"),
    ),
    (
        "oteryn:quest.formogar_mine_hoist",
        &[
            hash(b"a27c7afb8402fe6c8a278b29175bc591979b4a8f5f7d807dd351a3fc17e8982d"),
            hash(b"94a749650b719e1d0221aa6ae103980b293e217efbc39da5e294e07a3f60987d"),
            hash(b"4dd6fb32f7883de4278a7096fa5a36ae077efa682522ae94abf97d8f02c1242c"),
            hash(b"573f5ae9cf08a05018a99b7b773797326f93a2fd2e62025f5541bbcafb8795e7"),
            hash(b"011e38be924e9587dc34a60e68ce55785a2813422ceeb40d35b82bd73a1857a0"),
            hash(b"27004a9af9cc1bb7b59f061b9bbbd8b01a00e0f320a9d1e3682e91a41549ebdf"),
            hash(b"2534afd2b057d81dce6c819eb3287d0a3e5c2f45de5e566278dd4960a1db1911"),
            hash(b"23b3dd6ef1bb877686122ca1d97412221ec735bab162680a08b94743d8016bf9"),
            hash(b"d91460774be98a4b174ae1c83d7d2c7e7efcf5fc5ac115f7cd60ae12094840fa"),
            hash(b"617bff2ce025747e4a7747fce2009d039c79c0416d2ba226ed735d0ea5d76ede"),
            hash(b"8e6dd324609ad288a973fc96293b0d8230bb51f8093f6e676199e7c173b6a191"),
            hash(b"717ed235f59e2a87f75331f18199877f1324995ab8c3cf2d80cf52a1593d74ab"),
        ],
        hash(b"17d1d5c6239e5a9b23e4fdaa6ee89231368e507ced80608c055b9f66ede55ebb"),
    ),
    (
        "oteryn:quest.giant_smithhammer_quest",
        &[
            hash(b"00820d29d902f9dd224a82ec10210292e273d8d2d98a758280451d3a54f338ca"),
            hash(b"4c294712b959c58cfc957e27be05b89278dedecda374e8f8a242169c81319722"),
            hash(b"aee6849e771f86af9ac983344207ba160da0f0889441c0ae148b8c0a4d4cf4cc"),
            hash(b"9501a6b0ebd1a3c91f01f62ce60193d4e60e963b89b35dd63874067e60b7a211"),
            hash(b"5ce048870a692127563f83b2766a0b89034d2f74b09bb75c67826608d3f6ed64"),
            hash(b"a5a9171709a883b61fe485bf7f11f04cdd7cf3bad7c3af22c2a977627ac0c3c6"),
            hash(b"4db65fa625c6c170dd62e21fac749c3052ff2d98c9ef6257ea64693373647b04"),
            hash(b"8c6b244adca3ac947bee105824abdc268648729a62add19adc897cc47845b1f1"),
            hash(b"ae411e4ba985d12638e50fc7497cca6ca52ce87e02e2cb7b1382b9097a89ea5b"),
        ],
        hash(b"50bcf5c02dbbbd3a4ac6326dcd43ea563fa96fc8b1ca5d9274d3aa989a04d215"),
    ),
    (
        "oteryn:quest.goblin_merchant_quest",
        &[
            hash(b"0441ba70dc3784573be31f1cff59e7e6954a4d552652959a19c2786abd305b3d"),
            hash(b"681ebe711c3e9c9624881d6ccd9ed49f4045563e6429329a516ebc0cb496f5f8"),
            hash(b"26d7d2303a2ccd81de839f3a3653db3613762e14fcfec7573cb10c860db3bff0"),
            hash(b"e5374a03d334a81681c8124b29a64a9a256ab626e7b242b10be790684136fe46"),
            hash(b"cdaf632abd1feb4f61b76a2e03eb6c1bcd604b7e5f1bdff692c1289aea567b63"),
            hash(b"3b0c0bf62b5e6e48922f569a845c4362af96e45e7ed1d5861a61bdc95eead228"),
            hash(b"30c5f41357098fd2eda299fc3e35bb5f1d69e8469872f1d3368fc4d7792041da"),
            hash(b"fe96732992ad3b207b75433d64569fffc0792eacc0eb6e2a16e80a636d5046ad"),
            hash(b"c47908e169bd3d739136df750c3d5d9a227e73e579457abeb054329c0c3d3b5b"),
        ],
        hash(b"6a7abf586d279cd807c0ebd03967cab2116fc3bb036e72072a9ac1fccf81129b"),
    ),
    (
        "oteryn:quest.grave_danger_quest",
        &[
            hash(b"5c6e9bc04b7dc5881f879e073bf3165d452e599d3633b64416cf1f611ac9523d"),
            hash(b"540cd73ad49e78251491ea0266f3930f000b57c26007a5fcb0dcaf2bea4a4113"),
            hash(b"676537a62b92f7b97f27da4c44aab3fbb5dc1bbcd684c5173d99905a0927416a"),
            hash(b"4736dfb1c2085d6000f06bb8a7cb811d4f55714a01e53f5c4f35a79b01db902f"),
            hash(b"b29cb579067c778ba2fa8d4fba288bb8451dfb19486e87499877107d4f160789"),
            hash(b"daec3ae8d16f98a0793bb3fdee1d20baacb36333f8f28bfa06b9f810d7a5c1be"),
        ],
        GRAVE_DANGER_PRE_ZELOS,
    ),
    (
        "oteryn:quest.grimvale_quest",
        &[
            hash(b"8d5144f88d2889bd95d34648f36383a90b0bda712e4bd2f2b40d0256f0f854cd"),
            hash(b"ffc0064a21640b08fd5cddd020cac005af21aed2fc98c8a0c76369e3ddbd33bf"),
            hash(b"1eef1d1432518c55c87ff99b0462d5d0f43ba2412d3aa9873156df53ec9509c1"),
            hash(b"bf28ee0fb34e8cb739fcaa7c0f6717f1eafdb599e54afffc4f94ff04042a2ef5"),
            hash(b"bcfa73062ad864018ae4788e1fb314e73c105d5e5c06429dccae36caaba8e558"),
            hash(b"6b3088673629c1cd58dbbd984e4d1d43eb18ba15e571584859f92ea46b81eb2f"),
            hash(b"efd7667dbc0334f5c4213ce9bff5f53edd9d090007eb9f4c6a0f998fd9e5fcfc"),
            hash(b"845f231a52f3b61457c2bfd659756cc076c73948215b0c1e4e5c686873dad697"),
            hash(b"be926e9f2acf5908483637cc2f83c79dbeb7b3418c4051cb43a2ffa779233d65"),
            hash(b"efe0803a67f5d52dd56ad28b9cece21419f5b7109b0f57752ebfc6eb2f978d17"),
        ],
        hash(b"8485475de7287c1d16beffe6e14612fac04e2c8717c5c25ffb49012ea79d4de8"),
    ),
    (
        "oteryn:quest.grimvale_quest",
        &[
            hash(b"8d739e34de08f00342139183123982adb253d99776829429bcccaa471136702d"),
            hash(b"87207e32015277e46a85905acf5e59ce524c22817b920255eeb62a7310f68923"),
            hash(b"ce0357431a6feabe284f18419a37c22954712d3db6f2d0fe6a48be04d2df7360"),
        ],
        hash(b"a12ba535924a59362bc81815385cc2164cd29b0a666f71c94340ff98a5a3970d"),
    ),
    (
        "oteryn:quest.heart_of_destruction_quest",
        &[
            hash(b"b6ee9b7a77b8c4022e4ea0255624491bc49143aadb19becadcc4254e9a110c5f"),
            hash(b"d562a2963056485a18d5066552f7ece897ef7642bc2d4c703baebea8cfd45c88"),
            hash(b"ca161893db0debcd005d1359f804106925c73f3e9fe397abb2fb710425dbb157"),
            hash(b"b49004b3ac6547cf7f916ddfb0b343e2fd4a0315bcdf1d46c71f1a66def59154"),
            hash(b"31d2eda46fbc8ceb31b0f874d61ac3cd5fb4a75b764007cbfb26753a557e1042"),
            hash(b"e82d27abd4cf3c63aec484c243af15969b50b182ba5fd53e615a89b2682b0f73"),
            hash(b"2848fd802cce5c88b001f01289c0dac7af6b769c3529b9ac3fd3278ef056a405"),
            hash(b"939300991b2aeba03d7caea13110e0c65acc2ba02d6edeca688d7bb010e49f80"),
            hash(b"24fc148f94a14a65c654cb3c583396ecd78928dfe925a3e02d96d4b939f3f0bb"),
            hash(b"5fd58496a9bbec4ab0feda817d182f73fc9b562cfeee6c48ccec84df16fe064d"),
            hash(b"d2b693bda2cb942c371056f6267c980bedff85882b81dbb1e3661732ba4b6e5d"),
            hash(b"6932cd6660ef753b3d772eb61d25630e8885af55542c486a1f5e22be6d0c4abd"),
        ],
        hash(b"4d4d919cff9c211b7996f838cf149b5ce8ea2437509eb323b65eaf8535d3cb5f"),
    ),
    (
        "oteryn:quest.hero_of_rathleton_quest",
        &[
            hash(b"f7654ead9fe5aa6b83b20943a64555d54534d3822036faac0b3b53171a90cd97"),
            hash(b"8395212c1ba468cb27802cf62a6235028b8b4500f9b4bcb053711bfda65fef1d"),
            hash(b"36e6a39b51ab64edf9e285c81cb6248266c201b428f61841c490d136db4464e0"),
            hash(b"13841887d2cda6862f0898037cc6441d42b704872ded826dfbecb3261a7727a7"),
            hash(b"3565804c6beed42b4e4f88d875db68388c3b6ec34df17e0d892881ebdd46ca14"),
            hash(b"d7d6e50db66e0c7aafb8d00355f40bd531d470a3ca8a7c04da4f9255d515acfb"),
            hash(b"1338afbd82ba65494e5565ecdcf420ee35945e6bb146e54bccbda05d2e039791"),
            hash(b"ad269982a9bdcc24960f74f743fe239aa043e4a10e123272b0f6949027847954"),
            hash(b"7b5d449d50f32ca6d1a72ff58aa3c557f882358d32cc42259ea8614f7934bd05"),
            hash(b"45f1e1cfde073c475a485ef92d29e9b6177b6e3fa1de7df67e4e2652aa3c462c"),
            hash(b"59828756c8cdfdfcef9853acde04b5b420d372f1ca7b021213c2423ffa1469dd"),
            hash(b"bcb632c2d8f98ea72960400637dcead1438c7267366415c3836be9a71e8963fd"),
        ],
        hash(b"a124f146976b28bfedba9bf73d43e425fed9267ba60e7c23a523faba0bd11b38"),
    ),
    (
        "oteryn:quest.hidden_threats_quest",
        &[
            hash(b"3999288fde0b6a6b2ce1a351f4a361edcf085b81d7e51e9ee4757edd436a37e4"),
            hash(b"c605417d3767ce5d646d6fd8f78eb64fc7c742ad26307249aa7205a49625e338"),
            hash(b"c00b18f773d09c9c372771d066dc470d85365aa27bfd2a1014583812cbccbd9b"),
            hash(b"0a77d4d929a6c9719f3f39eb88a631595cf515da121f64fe84b4dc5e63826823"),
            hash(b"997c65cbbd982f65e0099b3071c1708962f1d46ad2e37bfbc24f90997281dfed"),
            hash(b"fc793d42c84350dbba73b31753ca10b1b94ee114b9c8d67c4cac9b2ad848b0e7"),
            hash(b"1350f740c2780c11c22786cd4e0449c79f22fd245a47803bfaff85c44ecae2ae"),
            hash(b"53345631c518ee8fd246468ff795ad043eb77d207ad03daaf2b368d5789015f7"),
            hash(b"b9fd699bb82723a99a039107862d2920348cc47e38ab1dd99d8df5b3769965d9"),
            hash(b"5710efb6a47e898a65a81660b74ee74e469d1ea3e4ceb14b5e3a0b5029ed4215"),
            hash(b"8cbf1b4b88b94598939d9f352e1a4a69a2ba5ff13d0f5486d1f59eff8ccddc2d"),
            hash(b"824fcc3e8d29376814c064b0c6343db5319456c1c186318caa16f8449a453f12"),
        ],
        hash(b"0863383d44e7c74131f8d5424156f50df17a5ceb675eeb1be02218b288ebeadc"),
    ),
    (
        "oteryn:quest.hydra_egg_quest",
        &[
            hash(b"bf21c8ce62fd697df94d9125c787278372f8869088542a1a718ec7ba814f7dad"),
            hash(b"93f799015394a36b5896f0a862a860befd3f55a871778c5cfa2cbb6aeb1e35a7"),
            hash(b"9b29515bba98d0b790f0bfdaa746c0223b6ccccf328e369370bcd9993a5a5067"),
            hash(b"9e0e1064ccff5db2a9a3c7272e783136889ce9fe8721aacdae663e62f3423c99"),
            hash(b"4410ec5c32a8a9991447e39703d77bcfb0145cb09c909765ff571789938ac534"),
            hash(b"165adeeae7115720f419bc2aa99d6a942b24dd8b5a11af44016929c566335ada"),
            hash(b"afabcb21148c24b6a84813da6046861ff35ea512193f4dd2e775234193336049"),
        ],
        hash(b"78c0d4800b0094afbdf9a91ad444c7b8adbad1b2c6c5d8b3b48602837c69ffca"),
    ),
    (
        "oteryn:quest.ferumbras_ascension_quest",
        &[
            hash(b"06686721ac1b4e2b9b8055018119ac9ac486bcc30976644dcc2bc1cd021f9811"),
            hash(b"90726ffb2298ce404833c2a08cee70eb699dd600256d2edf6763858d83697685"),
            hash(b"05cdf255318dcd268826279656a9d779b53b88b8030efb2dc13600cb756d4b64"),
            hash(b"87fac0d81843121fb8e0555c18f0497b81c9ab311058ab0547683c50200d602c"),
            hash(b"046bc3914cc79a5d5f746a6dd56bab3ec6d0c77db6282615992fdb29cb3f3348"),
            hash(b"b78d634978fcca046d0a4a9863448f6bdce8768754d80fa14fd040260a7834dd"),
        ],
        hash(b"2c5453b476d04277fef5fcb9a0816805c039d3361eea70bf28ffda1846693c8f"),
    ),
    (
        "oteryn:quest.forgotten_knowledge_quest",
        &[
            hash(b"2a0e84e7f04fe4eafff4c3824de035250c01f8c9317feb2773ba11391678e00b"),
            hash(b"c5e817a79d863a9385dea01bfb4ab98f824a3a7d9be6656a1ee0ad1f19bbcb35"),
            hash(b"372df6f08b7588a01455b9f2ffef138d1bb52c70ee7b6ddde117babdd098b874"),
            hash(b"e3b513a35624575283574370f7be62eb6b4edd46954d77fd99d8338fa437e569"),
            hash(b"b8de92cb0d194f955969ae0e85b6ce47e18849b664742cebd656780cf6afad38"),
            hash(b"1f2491941e888347f73919d391ecfbedbea6f1fb03433ed7e7edb5b008176d23"),
        ],
        hash(b"4c96930f43d73c762b1f0e546c0f71aa11a24a504fbde760e03327b4e0db74ce"),
    ),
    (
        "oteryn:quest.grave_danger_quest",
        &[
            hash(b"5379f875a00f92429abeaed968037bf4e2778416c0b62a7b4f31cc2ac7c4d0aa"),
            hash(b"622fd073a0be3b84c8c78c515db66bf8d09f18ba6fadb009b469572269c7c096"),
        ],
        hash(b"286f3e0a4fdaff0ae2a14494889fe2d3492c5bbd4d8668a4f9b2cdaa48e37e7e"),
    ),
    (
        "oteryn:quest.grave_danger_quest",
        &[hash(
            b"69f766380778b7206750fdb0c61124d6b2efba92d7001502012d7fa1d040b1d0",
        )],
        PUBLISHED_GRAVE_DANGER_LIVE,
    ),
    (
        "oteryn:quest.grave_danger_quest",
        &[
            hash(b"5605ff5538ecb520e1a22c62ec5d64f8e6b7ffef27712b0c1492174247b9ee74"),
            hash(b"de3fd7c3b92165f4cc71c57effa8beaa5a90aa8a305d365f22fc51a82baad1e5"),
            hash(b"5e996375f282ec9d2d3b9d0fb17f46e3b19e8ae4443f6bf336299dedb010ad7d"),
        ],
        hash(b"9f3e5b1cb514d0aa4c8b475fd041fc61910791a53da2ce3ebd1cc80c9d31d2ab"),
    ),
    (
        "oteryn:quest.the_ice_islands_quest",
        &[hash(
            b"2466334ebc8e1fe1c21a06e2eaec92d0048920c28ed8cf1abf27ba2a0038167d",
        )],
        hash(b"b31bab1af5526262b5b0590cf13b3b99947d18fe0d40ff1fbbbf24189199fdea"),
    ),
    // Exact citation refreshes measured across the integrated content train.
    (
        "oteryn:quest.ferumbras_ascension_quest",
        &[
            hash(b"b5c362e28e85b935de1d7013a6cac14af4762101b7180dfa624a8199284ce206"),
            hash(b"bf08b3e67a14405a9e534c8030cb1a6dbb1bcb324d40feb10e8829fb4bf9f5de"),
            hash(b"4cb4fb97f08bd127e0dc854cb58d77830c7a1b52de2fdb7e70209d4fb9e81d69"),
            hash(b"22b97abe5fa416abef3231392e3d0239b6f7117516d447599ef018bd3ee83b84"),
            hash(b"37f66c77148dc824bcc1f3e2f47dafc213f7e712cc138cfac697b3b74a4e6349"),
        ],
        hash(b"e612ad0f379b601b86b10d7c2b46d8e8ac7ce64c828cc12c5e4d686b9bf49620"),
    ),
    (
        "oteryn:quest.forgotten_knowledge_quest",
        &[
            hash(b"6aa8ccd292372accd01854fad5cc220d5af321308631bc1658172474dc005c20"),
            hash(b"67cdfc865296c128468cb3914da00bbb89fdcab9211a57879df2f1023c249f3b"),
        ],
        hash(b"2c3b037dd13d724ea7b0371afc5756318c94d91285bfc6620aa710bb3005899f"),
    ),
    (
        "oteryn:quest.giant_smithhammer_quest",
        &[
            hash(b"2e4114efbc89f46d333713805e8ab81bc8c9205e5f213efbf96e71ab9e7aaaa3"),
            hash(b"4e500995e5c4e532c0c1a5fc42d8dc9aef88a551b177fa2762f1225d47df12d6"),
        ],
        hash(b"4242553063eec3ce16dd533c848c3f6a5cd716943b713c53a713ff42d8c80ce1"),
    ),
    (
        "oteryn:quest.goblin_merchant_quest",
        &[
            hash(b"649dd6d0d108b695fb8c2c6fa3f0f7bbefeb6228a572603ac1ddb32ecfb1e8bf"),
            hash(b"040138a3db251241aea648bfa4eb3d513445403534f7fa51ecef4623a90b2f7d"),
        ],
        hash(b"52f34079861497c5687b92fc1b02cc48bfd5072af466ca308c112c946c25f81f"),
    ),
    (
        "oteryn:quest.grave_danger_quest",
        &[
            hash(b"5cbcc415adb5bb8ed3b77d0729ecff0950da236c0d0daa2aa03d4d1310241d18"),
            hash(b"3bdee16746deca8cdd330199b8a0d495d43b33eefa61adfa5cd88a1b1a8d5dff"),
            hash(b"979d30cef6af5f4427051a8ccc3e2bb787d12a21522f3589c68122012d67f998"),
            hash(b"7882b58653e8573910ede3d0ece761466e7f56594f5bfe641a15e13ac9c3321b"),
            hash(b"3d94fb1ce4c96583521ada6c229dbb0aa4600bd9afde7716aff81ab81e3bdb27"),
        ],
        hash(b"d1cdf6655a94744e239e485b9051f8e7d073be20d228a64e2fd1e19eda40840a"),
    ),
    (
        "oteryn:quest.hydra_egg_quest",
        &[
            hash(b"4ccce72f5f05d84b3b7d08d6700eeb4870b3eb1fe51035c9a365a5eb8ce157ef"),
            hash(b"1340761bfbdacd2e05b795c423e911fd1f02ee51a231dde935656d42ac65e32b"),
            hash(b"63858703f4c6acb6c77c4fac6862ff5769ce231d15e9516cda3ace5e170e536a"),
            hash(b"a61848fb183124c1ecae4e9b37ef111aab518966688bbe8517cb56dab09f355d"),
            hash(b"6565a8b6235b7b22594f103d495aaca8a00cbca9139b0a7163ee5c616262dacd"),
        ],
        hash(b"ae002be99d3196b93a23087bd929766e6160482da9fc3f36e054d91e5acc32e6"),
    ),
    // The merged definition shards refreshed citations on unchanged quest plans.
    (
        "oteryn:quest.ferumbras_ascension_quest",
        &[hash(
            b"3eda6f18b7ba8bd7560ae3d4eb4de5ed735f4f8021e04531dfab984f91c4c235",
        )],
        hash(b"e612ad0f379b601b86b10d7c2b46d8e8ac7ce64c828cc12c5e4d686b9bf49620"),
    ),
    (
        "oteryn:quest.forgotten_knowledge_quest",
        &[hash(
            b"521aa6e8f10d26212ae457889fb4bdffe3b4e96727dbea71021fafff51d29a60",
        )],
        hash(b"2c3b037dd13d724ea7b0371afc5756318c94d91285bfc6620aa710bb3005899f"),
    ),
    (
        "oteryn:quest.forgotten_knowledge_quest",
        &[
            hash(b"f870f9bd8e845b28554a6cfc7d2b09a917de46b7ae302b7bbc882447806faa59"),
            hash(b"983ca7d7ec7db4c43718493cfd9cce425f48b13ae505f818cc0a24b8ebfa6dc8"),
            hash(b"971bbeec9b1935665f7176a730fd7534f59352895ef8c48c86225895d25f08c1"),
            hash(b"e913be62a3df03e769d9dc4dec0fdd0aafdbea1288c32f3a77aece5770841a8b"),
            hash(b"e5c50b4a244dfad94510fcde2d623182719619abd309a674a18432a81dfb191e"),
        ],
        FORGOTTEN_KNOWLEDGE_PREMIUM,
    ),
    (
        "oteryn:quest.formogar_mine_hoist",
        &[
            hash(b"5793c69f3f4292f99562de63251de77d79b564b279722c73ed9bc99fbd90f228"),
            hash(b"f5caa6d75827807c7ac05b75f56708a6e5b610374a7dbdc714ea1b5676f2c752"),
            hash(b"946dea5a95906468666b58285637c9fe74ec7b9f724efc24a17d565bec1d0983"),
            hash(b"4052f61cb87e0b49f1a6eee10049b73352256d9d8d5477cd66254a941ba34a16"),
        ],
        hash(b"17d1d5c6239e5a9b23e4fdaa6ee89231368e507ced80608c055b9f66ede55ebb"),
    ),
    (
        "oteryn:quest.giant_smithhammer_quest",
        &[
            hash(b"31d63448cc3ba6af1d86ae5ea4682621d67d4bdde20120c553a017565ae63870"),
            hash(b"a7a0181e70602b56283e1ada157412987b097dd3f9d8e38c11c1615e36d131da"),
            hash(b"f67d7247e770335a8a66bc6428e103a24a1095584ac34ddc3c79bb894f279208"),
            hash(b"d36a2b2828505419b7674278b105a97ee008f7d6a350f3e0e7786365c299328c"),
        ],
        hash(b"4242553063eec3ce16dd533c848c3f6a5cd716943b713c53a713ff42d8c80ce1"),
    ),
    (
        "oteryn:quest.goblin_merchant_quest",
        &[
            hash(b"070c30d713634e576dd534b627fab88bf309a04644fc2a6f57c15a70bc35fa01"),
            hash(b"2298c74f2c60f700390552127b09ae41208d8863fe2d48d28b361ce69259936c"),
            hash(b"3bf9b86e5bb7e77f0b9915214ffd04bdd626097e4d5d5dd6dd1346c1ac63dfc3"),
            hash(b"51b292b2287ecd77e65f7a1393af4d5ca3a485ecff8424e5ec0081adc7566d26"),
        ],
        hash(b"52f34079861497c5687b92fc1b02cc48bfd5072af466ca308c112c946c25f81f"),
    ),
    (
        "oteryn:quest.grave_danger_quest",
        &[hash(
            b"7922715fa64649c7ca78efb2b0fc7652bcb0bac9f8c53c4dba9100c938ab6c89",
        )],
        hash(b"d1cdf6655a94744e239e485b9051f8e7d073be20d228a64e2fd1e19eda40840a"),
    ),
    (
        "oteryn:quest.grimvale_quest",
        &[
            hash(b"cbfafe208ac50b4388b7aa17eaa5bcd00fe8c67f3d69a6c9c7d7edb93816ffc3"),
            hash(b"fa38e601a3933ba5dbf897edb895d552cd5464dec7dbc03056176bf890b512e4"),
            hash(b"6730e1650409795953b5ef941c04c22c5c14621d2c092a2144923372b5a96ded"),
            hash(b"84b15279c533c91673d28e85fd9e3429fd47b4887cfe74f4967158e2b1be6b5d"),
        ],
        hash(b"a12ba535924a59362bc81815385cc2164cd29b0a666f71c94340ff98a5a3970d"),
    ),
    (
        "oteryn:quest.heart_of_destruction_quest",
        &[
            hash(b"becbc71413ab034487e7d52d9875296d87b69c56f7c4ed9260285d9b0de6dbc7"),
            hash(b"a76804395e64caa7f24e6cfca2b47339cefabd53fe9fa1e2f7ec82b3b3798019"),
            hash(b"4c69b7d80c8cf74cc620b744409d22e8aef71ab9f6eff827967ef0e3fe1131c4"),
            hash(b"167a2e5f3f2fbb1df0c34adbaf25b85e2f4861e0f52536fe146ad410ef2913cc"),
        ],
        hash(b"4d4d919cff9c211b7996f838cf149b5ce8ea2437509eb323b65eaf8535d3cb5f"),
    ),
    (
        "oteryn:quest.hero_of_rathleton_quest",
        &[hash(
            b"59feeeb13a20845e73fd8391a18e503f7467cf34cd7aa2349ed9d823e5c5fab8",
        )],
        hash(b"a124f146976b28bfedba9bf73d43e425fed9267ba60e7c23a523faba0bd11b38"),
    ),
    (
        "oteryn:quest.hidden_threats_quest",
        &[
            hash(b"5c9939ebcf500ec027b7a75de3c18e375aab90bc98cdbc27fd7f65e328001863"),
            hash(b"3313df36289a231db2136c7d5dd01b96cdd9755d017647be47a76d1fb2572303"),
            hash(b"91412aa1fb294865f50f72d907abe080855dd132be3ad19c6f5ba968b299acb9"),
            hash(b"e2d079532ae3b2e7486b96a0eb4893bd2711585e195e7f92119bea3ac9e44d41"),
        ],
        hash(b"0863383d44e7c74131f8d5424156f50df17a5ceb675eeb1be02218b288ebeadc"),
    ),
    (
        "oteryn:quest.hydra_egg_quest",
        &[hash(
            b"e5b87a0da5361ca0f22c37557ae458747f6999c0d584cfaad66ea03dc81d8f0e",
        )],
        hash(b"ae002be99d3196b93a23087bd929766e6160482da9fc3f36e054d91e5acc32e6"),
    ),
    (
        "oteryn:quest.hero_of_rathleton_quest",
        &[hash(
            b"93ee1418d94eee361735ab7c37fd1fafe27b48e3f637f19d5c55e7de3f988804",
        )],
        HERO_OF_RATHLETON_PRE_NPC,
    ),
    (
        "oteryn:quest.hero_of_rathleton_quest",
        &[
            hash(b"9d777b5baabf6bd6b9b101f0ea0021e4ff5510421ff019adef67a3f069154b4d"),
            hash(b"0323ff6a7f308d96ff57229ef25a8fd2a170620105ea856ca725d8ba44602344"),
            hash(b"8c231ef4fb707cc6d2ef1e679bcb29151f6b2a5ebb384f58cce5e476de0a86f2"),
        ],
        HERO_OF_RATHLETON_WITH_CORRECT_REWARD,
    ),
    // q115 integration (#4030): the lanes' world-callbacks.json edits move the
    // completion242 source-fix receipt digest cited by these unchanged definitions.
    // Raw hashes measured with load_embedded_quest_state on this tree; precedent
    // 50ef5550ef, 49a088f95b, 4699fb13f5.
    (
        "oteryn:quest.ferumbras_ascension_quest",
        &[
            hash(b"4ccb3bab67ac74aeddbe242fa6d5d7aee7d9c0293d6f69553a0f1726d3d6c87d"),
            hash(b"babda9042a9bad6210898cc1905a94dae6a92521bb0a229780b0a0f8aa3b1850"),
        ],
        hash(b"e612ad0f379b601b86b10d7c2b46d8e8ac7ce64c828cc12c5e4d686b9bf49620"),
    ),
    (
        "oteryn:quest.forgotten_knowledge_quest",
        &[
            hash(b"03226ee34abdf6c2fad233b6840a5291c49de8ddd0b53ec6f01d5052575e8bc6"),
            hash(b"c10d239fab79c49905287bf4a9e214d97fe5ae82fd140f1a1973ed1b8935e072"),
        ],
        hash(b"574ac9da5dbd660644de67c2c22bd2c21e4314612322b3b2c1c4e942878bbd3d"),
    ),
    (
        "oteryn:quest.formogar_mine_hoist",
        &[
            hash(b"48bee6cfeb209e6cbc430b82746907fb4035f44bd6f8ad39929e735b1e2ac53e"),
            hash(b"ad7c03d05efdf9319559401bcbccc6c76e039e7939a3e18c85fc4855a685874e"),
        ],
        hash(b"17d1d5c6239e5a9b23e4fdaa6ee89231368e507ced80608c055b9f66ede55ebb"),
    ),
    (
        "oteryn:quest.giant_smithhammer_quest",
        &[
            hash(b"2a0b2ae44a02ba022fcfe6f3a1558301193a776d7032c7cf7f197dad6b6fbff5"),
            hash(b"4c058ab27752e4c2ade4c437ed553968c1abb2fef010deb5292de9c2cecad19e"),
        ],
        hash(b"4242553063eec3ce16dd533c848c3f6a5cd716943b713c53a713ff42d8c80ce1"),
    ),
    (
        "oteryn:quest.goblin_merchant_quest",
        &[
            hash(b"40729b6bcd122460cd4de30a08178fff6aa34761404dece333ed608ba1065077"),
            hash(b"5f3e44043d9e2bf227b59afede3cc6e942dc227a9fb6494548f5389127fa7841"),
        ],
        hash(b"52f34079861497c5687b92fc1b02cc48bfd5072af466ca308c112c946c25f81f"),
    ),
    (
        "oteryn:quest.grave_danger_quest",
        &[
            hash(b"da4e5fadb2f14614bf23fcbefae7efb298c275278766c1aebcc006baf434f9c9"),
            hash(b"f1fbe1ffe5d17c892ab93d36f5b477b58779d26c4fc9cfa15c727b01f9cd8baa"),
        ],
        hash(b"d1cdf6655a94744e239e485b9051f8e7d073be20d228a64e2fd1e19eda40840a"),
    ),
    (
        "oteryn:quest.grimvale_quest",
        &[
            hash(b"5037b409c74078bda6a66bab2f1581d286be6edcb33ce8407be6fc6730e42fa6"),
            hash(b"059e8359ed0d95edebe301c3ca51bc93ba0250897ec0be9a590aa6739b6dccac"),
        ],
        hash(b"a12ba535924a59362bc81815385cc2164cd29b0a666f71c94340ff98a5a3970d"),
    ),
    (
        "oteryn:quest.heart_of_destruction_quest",
        &[
            hash(b"135332e5b78b929157f749d2e93b4ef57e642cb6267c836e0a6bc22a77848b55"),
            hash(b"5794389d4178e14f84afb597b2edf7fefb2222b4dfcb426bf2da126b8409f07e"),
        ],
        hash(b"4d4d919cff9c211b7996f838cf149b5ce8ea2437509eb323b65eaf8535d3cb5f"),
    ),
    (
        "oteryn:quest.hero_of_rathleton_quest",
        &[
            hash(b"185e6320663e03f4f5f2c8cdc1fd0ae974ae87e1c32755ffe14b2e4dfc6be80e"),
            hash(b"697b455eea6fda31225a556d06fa48a184726080b242b7514a5b24f0a2ef9c90"),
        ],
        hash(b"29ad7080dc98161483e8a68130dfc5b3ca8178e4f5ec3b631f87d5d584fb1414"),
    ),
    (
        "oteryn:quest.hidden_threats_quest",
        &[
            hash(b"750e8196c10ddd3c374f3e1dbf9852e4960b8f5b36a28a2e307018d807670901"),
            hash(b"e4f3cf4437112a0a2b797692eafd9c829faee87a1c028374a0247423d60e1e04"),
        ],
        hash(b"0863383d44e7c74131f8d5424156f50df17a5ceb675eeb1be02218b288ebeadc"),
    ),
    (
        "oteryn:quest.hydra_egg_quest",
        &[
            hash(b"f1822e6c5cee21874828135208b2ee3bb7f002e263cc0ffa52914b1efa2e40d9"),
            hash(b"4fc7198875dc2e47e9bf5e3ec568f92c8a28bc1e83630ef57b7906af1325b71e"),
        ],
        hash(b"ae002be99d3196b93a23087bd929766e6160482da9fc3f36e054d91e5acc32e6"),
    ),
    // q115 train 3 merged with origin/staging 1ba2acf1cc: only transition keys differ
    // from origin/staging (raw hashes measured with quest_definition_hashes).
    (
        "oteryn:quest.formogar_mine_hoist",
        &[hash(
            b"f41cc34d74dbd181cbdbc6e25776dd525dbe8fa4382a2e0f26713a45e3f5c09e",
        )],
        hash(b"17d1d5c6239e5a9b23e4fdaa6ee89231368e507ced80608c055b9f66ede55ebb"),
    ),
    (
        "oteryn:quest.giant_smithhammer_quest",
        &[hash(
            b"076638b7a48c3a49a8c9a45372b9a1c56a74022ad32ca2909f76241419ce4677",
        )],
        hash(b"4242553063eec3ce16dd533c848c3f6a5cd716943b713c53a713ff42d8c80ce1"),
    ),
    (
        "oteryn:quest.goblin_merchant_quest",
        &[hash(
            b"4ea70ec57ff3fa0ae914bef4a819b37b4bd9a65552ff77ae12c676e0c373e289",
        )],
        hash(b"52f34079861497c5687b92fc1b02cc48bfd5072af466ca308c112c946c25f81f"),
    ),
    (
        "oteryn:quest.heart_of_destruction_quest",
        &[hash(
            b"49ae52fc7dad5c4da19664e4ddba5da890f2218f65e2001335a3a71582fe1bd6",
        )],
        hash(b"4d4d919cff9c211b7996f838cf149b5ce8ea2437509eb323b65eaf8535d3cb5f"),
    ),
    (
        "oteryn:quest.hidden_threats_quest",
        &[hash(
            b"c8ac6eaaef72b6a2fc35ac7e384dbdb7596b3d7caf73f9a35912133fe57757ea",
        )],
        hash(b"0863383d44e7c74131f8d5424156f50df17a5ceb675eeb1be02218b288ebeadc"),
    ),
];

type GameplayPredecessors = (&'static str, DefinitionHash, &'static [DefinitionHash]);

const NEW_FRONTIER_SOURCE_PIN: DefinitionHash =
    hash(b"e947f2485cdf2c3094ba301e71369a208d98b017d08aef8e727705a992b6f0be");
// The Mortal Combat arena sequence follows the authored passage pin.
const NEW_FRONTIER_AUTHORED_PIN: DefinitionHash =
    hash(b"56e5e990d1691edac9b156855775e00c1fef5d3cb4fd0292e0bef6169ce9b35e");
// Before the Mission 8 Ztiss and Mission 10 Chrak and Ongulf writers.
const NEW_FRONTIER_PRE_HORIZONS_PIN: DefinitionHash =
    hash(b"681e73c68604d4488d59e5b6007e1db4aa297a234a7820b9b1d6bbe79f517407");
// q115 train 2 adds the Horizons offer and reward route after the arena sequence.
const NEW_FRONTIER_TRAIN2_PIN: DefinitionHash =
    hash(b"56e5e990d1691edac9b156855775e00c1fef5d3cb4fd0292e0bef6169ce9b35e");
const NEW_FRONTIER_PRE_ARENA_PIN: DefinitionHash =
    hash(b"01379af8fd71e9cd2d6fcdc60ded0350a0e24dac00136fa09a5a736d8eab6963");
// Measured on q115 train 2 merged with origin/staging 06e9e18eed.
const NEW_FRONTIER_NATIVE_PIN: DefinitionHash =
    hash(b"bf0e2174f7fc88a14bc30274b1fb20fbffa3f0acad041dd400831a09e12cd775");
// q115 train 5 (on origin/staging 5e34835c38) adds the Mission 7 prison hidden note
// track and its secret door callbacks; measured from the authored and native loaders.
const NEW_FRONTIER_TRAIN5_PIN: DefinitionHash =
    hash(b"f2d9f78c1c005d126a11179c497869ffbf23ed1a221e6f6b7870fd5241545391");
const NEW_FRONTIER_TRAIN5_NATIVE_PIN: DefinitionHash =
    hash(b"a8b248cbef41645adada5e62910556debbd7fcacafa9a9e45e93367a73bacebb");
// q115 train 5 on origin/staging 5e34835c38, measured from the authored loader.
const BEWITCHED_TRAIN5_PIN: DefinitionHash =
    hash(b"af67741739e080633e0067fdad6e27d542e5f0d2c0e294b75000ffc001a3e1ad");
const BEWITCHED_BEFORE_INGREDIENTS: DefinitionHash =
    hash(b"74459527d0040318a2e0000f68e11ab4e6ca4a3acc0131eaac63fdb32ab2aebf");
// origin/staging 5e34835c38 pins of the quests whose definitions q115 train 5 changes,
// measured from the embedded loader on that commit.
const FURY_GATES_BEFORE_SEAL_ACTION: DefinitionHash =
    hash(b"a0d05fbfdee91caf99662ef4218167f6832dba6e0fd400ab489f2c89e0207206");
const PODZILLA_BEFORE_GUNTHER_ACCEPT: DefinitionHash =
    hash(b"d9f6edd297c0abf6a792c4db5b9c7883d3c29227693cc8aadfd1eafba2d67bbc");
const SECRET_SERVICE_BEFORE_TBI: DefinitionHash =
    hash(b"bf39ff14b98c9ba157c47d74940de4734b73ce2bab4994772820fa4bedf089a7");
const BATTLE_MAGE_TRAIN_PIN: DefinitionHash =
    hash(b"bf24b693b8465b1fec5abb34015bfba0de01da69addd023156ec598fdf14ebb7");
const ICE_ISLANDS_TRAIN_PIN: DefinitionHash =
    hash(b"2eb05dabef70f2009581381cb23fa2bd3c4cbd966b59dcc8fe36358587b0f9c0");
const ICE_ISLANDS_WITH_SVEN_ROUND: DefinitionHash =
    hash(b"e6b0b286b245f5d8ed85d2abe62746268e3eedfcd73cbca71adb579d7e093279");
// The native route is also loaded without authored bindings. Keep its exact predecessor.
const NEW_FRONTIER_NATIVE_PREDECESSORS: GameplayPredecessors = (
    "oteryn:quest.the_new_frontier_quest",
    hash(b"61034f9e3365c8817d659f8ffa59a0f21e404d2a41dfc6099a48a5cedd71018f"),
    &[
        NEW_FRONTIER_SOURCE_PIN,
        // The native route before the Mission 10 Chrak and Ongulf track bounds.
        hash(b"814bc54103a2a42287b0518b2d56cdf2b319945eb0226f083c72b880866cacd0"),
    ],
);

// The staging survey and chamber tracks keep their previous save identity. The q115
// train 3 merge with origin/staging 1ba2acf1cc re-measured the current pin with
// quest_definition_hashes; dcc9003ce8ad is origin/staging's pin. The q115 train 6 merge
// with origin/staging 307fc909 refreshed the definition shard citations and measured
// 0b382eea9acb; 736fef4155e9 stays admitted as the train 3 pin on origin/staging.
const CHAKOYA_ICEBERG_PREDECESSORS: GameplayPredecessors = (
    "oteryn:quest.authored.chakoya_iceberg_mini_world_change",
    hash(b"0b382eea9acbf0a157d4ad82d6c5e55ac5bcbc5f1252fb401367c6bfb38a23c7"),
    &[
        hash(b"dcc9003ce8adaa91ab3c64f09d851ad985a939736cee59f41af9d89340d9c8e4"),
        hash(b"8117124412f55078b97942eb7c7ecbc7796ffa2213019dd6f80fb5b8f453babf"),
        hash(b"736fef4155e9c4f022bc1cbc5913919eff636567a6c43ea8bde3fe8b7aabe7a8"),
    ],
);

// These definitions changed gameplay. Preserve their exact saved pins and keep the
// new rules bound to the new hash. Existing absent-track defaults did not change.
const GAMEPLAY_PREDECESSORS: &[GameplayPredecessors] = &[
    // q115 train 5 corrects the Fury Gates seal action. The previous pin is
    // origin/staging 5e34835c38's pin, both measured from the embedded loader.
    (
        "oteryn:quest.fury_gates_mini_world_change",
        hash(b"61f1aca8c9fc202521b7f7aa8b64b4411bdffe50f6628030e06bdf33022477b8"),
        &[FURY_GATES_BEFORE_SEAL_ACTION],
    ),
    // q115 train 3 merged with origin/staging 1ba2acf1cc (train 2), measured with
    // quest_definition_hashes. The previous pin is origin/staging 1ba2acf1cc's pin.
    (
        "oteryn:quest.a_pirates_tail",
        hash(b"91f101f8fde3b40d48238b22be7692e1cdca8b48e1b984a6721a32cd3962c10d"),
        &[hash(
            b"6a213c86c85ed2f9a00df0d295c655c9f2f1023609b8019ad95262ccb5b8e6d4",
        )],
    ),
    (
        "oteryn:quest.authored.last_creep_standing",
        hash(b"340ff031414348a3145472c6e8ccd0143a7b3d3fd283ee7e04af161b0fd8c31f"),
        &[hash(
            b"532a642ea9b83191b0b749a1c2e832a6cb0b85c34c8aad1b05be46f4ce837689",
        )],
    ),
    (
        "oteryn:quest.dark_trails_quest",
        hash(b"e8ad9c29d505de4bd20e701932281d64e7620cbe5e16016192be72614df545d3"),
        &[hash(
            b"e1c0ccfd0bbbd1726853732d3110d9602e20ed7146c2d3dbb46f6c3ea1591dca",
        )],
    ),
    (
        "oteryn:quest.golden_outfits_quest",
        hash(b"9b195d21aeaf6add4698dd8d0b57689a471f59b8d32eb825bad9dadd9ea562d8"),
        &[hash(
            b"70331b045a34a984b4554df6b9ddc28c69e98137c5db5f12c6be18dbb95c83dc",
        )],
    ),
    (
        "oteryn:quest.oramond_quest",
        hash(b"ff7fa8f42593d417c8ae19fc00803787a9f6f11fca43564785ad9d6f6c234e9c"),
        &[hash(
            b"b60c33502c0462edd9c2db8ff0d85a7f5ba0c6e1665fc6616146073d0d45d0ed",
        )],
    ),
    (
        "oteryn:quest.pilgrimage_of_ashes",
        hash(b"c4741651e400c7b96252a6361f54b5e1aa0a2f1fd727aa6cb129753a39c94304"),
        &[hash(
            b"0ade3e6fa8048134c119ece949eb80c9807bc4a8b6131d131a48c59125ee1790",
        )],
    ),
    (
        "oteryn:quest.targuna_quest",
        hash(b"27e5b9cfdb622bd9c644c340e96b7afe3eae0fef0e4d2deae6b3f3e255eba79e"),
        &[hash(
            b"b4e97aa5a3b853dc763c71393bb5676534fe2015362217ccf0ef62becc3d2397",
        )],
    ),
    // q115 train 2 (int7 + int8) merged with train 1 (origin/staging 9a08f65d7a), measured
    // with quest_definition_hashes. The previous pins are every origin/staging pin of the quest.
    (
        "oteryn:quest.bloody_tusks_quest",
        hash(b"8f6992f921abb9f48d7baf23ae2b757a60928f4f9143b64e064de06fff5a0b17"),
        &[hash(
            b"9b975b0049889a6b4376b61c2c5d73d33917ad3fd4fa4e4db16adbfea68fbc73",
        )],
    ),
    (
        "oteryn:quest.feral_trappers_quest",
        hash(b"ca878dec272a30a10a4fa448281d9b47f98faf69ecfa2f123fcd7dc5727871a0"),
        &[hash(
            b"5106903b6b3ac9e3457c086bda39f9f60dd4d26dcedbe9daab861880c41997bd",
        )],
    ),
    (
        "oteryn:quest.frosty_percht_sleighs",
        hash(b"312f190b488eed4576a05176870ab7cae3fc820e9474ca46d9fd4a685f43c295"),
        &[hash(
            b"88627541c8aeadf7bd61a8e27cb4153fcebaa0a338fdcb137b86c72cde2eb4a8",
        )],
    ),
    (
        "oteryn:quest.liquid_black_quest",
        hash(b"11a364a8b8d6e5964222915c68d1328117781c9f52df866a673d480197fc7d43"),
        &[
            hash(b"16616a5094151362eae58d3491cead712dd364dbf6a3198d79422e74e9ad3e57"),
            hash(b"bc7dbd9fe4c0b359e6bbcb328266a29851425af32446b0b7e7894e5f0fdd6156"),
            hash(b"d892d8c9fc0570bce1884d7dc153a7556a2ce88cd91e1f64544abd51ac6d91cc"),
        ],
    ),
    (
        "oteryn:quest.machinery_of_war_quest",
        hash(b"928732ade19d7137546fa47c32c1e4e4b673f44d5b6471d5754b7308e5ba458b"),
        &[hash(
            b"8c2d2e1340747bb1a0ebc41ea1a86ba2442c84c23f5d3ecfcec0697c8970d868",
        )],
    ),
    (
        "oteryn:quest.oramond_quest",
        hash(b"b60c33502c0462edd9c2db8ff0d85a7f5ba0c6e1665fc6616146073d0d45d0ed"),
        &[
            hash(b"0f34901db811a0f602cde082799c50916065f4f5ec69599a248ef0c0218c7491"),
            hash(b"14add68a6b9dea227e09d5890b113dde1e4e0598b5020cea0a1614ca1bd34792"),
            hash(b"38125a702672ceb00b1ae1d01c2e677178b8620971ab912bf058ffddd44de09e"),
        ],
    ),
    (
        "oteryn:quest.primal_ordeal_quest",
        hash(b"82ecae838abca77e4a1de7feb2f4647fe9ac7b140b0ae0314980b6239d2de785"),
        &[hash(
            b"9d64cb26f7113c784b42ba764a80fa604dd0111cc7dbb41d80e2ec643ee4e9b9",
        )],
    ),
    (
        "oteryn:quest.swamp_fever_world_change",
        hash(b"584b3df0c404bbbd8535e97620db2f7506197a265484a6183bfa41c999d840b2"),
        &[hash(
            b"9b6932cef3941916364279b6b5ab7ae42c404e4f5985406c1e11cfb22f0c4a2c",
        )],
    ),
    (
        "oteryn:quest.the_dream_courts_quest",
        hash(b"98c56662279e833a7eb8ac51c9b7f50617da843296f61af6b8d3a69d306464b5"),
        &[
            hash(b"c53400c5215eeb2c1495d2ba95752eecc02564f0dbfad5dd81a5fcea4ab18282"),
            hash(b"1eb9fbea037f10b221d1e14b2e8dde8dd4c102191e51b379ad299cc539b72a14"),
        ],
    ),
    (
        "oteryn:quest.the_ice_islands_quest",
        hash(b"ecc550cc6a104ed087567a44323713533b933a7bddfe68369f50650736078fc9"),
        &[
            hash(b"8795c038873f036667b9c75335f73a80544b12e25fb72e7da15f90531c4e388d"),
            hash(b"2eb05dabef70f2009581381cb23fa2bd3c4cbd966b59dcc8fe36358587b0f9c0"),
            hash(b"299b92c459921a7f30b4128518dc869fc7e7f6de3d50dbcf3be09ee05dcb44c0"),
            hash(b"026ddacf9e11904f68123efbfaf0f8b19337ad6fd717809e2bf18e426d30a0ae"),
            hash(b"fdaedce30df4cf940d0022e341e5c0e9be4025a17564ae8f0fed960e350cfe4e"),
            hash(b"825a74759b817bb6d3bf39bfb339748ef62a5e30d96d5d0e2b93022734a71a6f"),
            hash(b"b31bab1af5526262b5b0590cf13b3b99947d18fe0d40ff1fbbbf24189199fdea"),
        ],
    ),
    CHAKOYA_ICEBERG_PREDECESSORS,
    (
        "oteryn:quest.outfit_and_addon_quests",
        OUTFITS_WITH_DRUID_GRIFFINCLAW,
        &[OUTFITS_BEFORE_SHAMAN_ADDONS],
    ),
    // q115 train 3 enables the Isle of Evil journey; measured with quest_definition_hashes
    // on train 3 merged with origin/staging 9a08f65d7a, which has 9721e8ec25ac.
    (
        "oteryn:quest.the_isle_of_evil_quest",
        hash(b"063525d5b372fd2b4063fda23fedc59308e4bb5d155c286408c6cfcff58abf36"),
        &[hash(
            b"9721e8ec25ac03ff586884eca6d0e5ebbb3d1e283b7ec80167228030437b8bf2",
        )],
    ),
    (
        "oteryn:quest.oramond_quest",
        // q115 train 1 at 99d27f225e, measured with quest_definition_hashes.
        hash(b"0f34901db811a0f602cde082799c50916065f4f5ec69599a248ef0c0218c7491"),
        &[
            hash(b"8ffb414209f642f1fe046e244768457c3d68225e289eb20720edb38c25c19ed6"),
            // Origin/staging 4acfc377b, measured with quest_definition_hashes.
            hash(b"14add68a6b9dea227e09d5890b113dde1e4e0598b5020cea0a1614ca1bd34792"),
        ],
    ),
    (
        "oteryn:quest.hero_of_rathleton_quest",
        HERO_OF_RATHLETON_SHARED_TRIALS,
        &[
            HERO_OF_RATHLETON_WITH_CORRECT_REWARD,
            HERO_OF_RATHLETON_BEFORE_REWARD_CORRECTION,
        ],
    ),
    (
        "oteryn:quest.authored.make_believe_quest",
        hash(b"649c365591d76be1aedab36653b3bc3ecada1f8f85bfdff829e74f021c252604"),
        &[
            hash(b"ef1d939e05c8ebddf929540df52d6f8f5b801207e88df1723988114d2c38593d"),
            hash(b"aa48e6693ae776c9a17a32d3e14f9d9afcf3aac7cbc3ffa3c768bb813e2633a8"),
            hash(b"2f62060bd76b8d626c63d7faea1e4e6ef8b2d02e103c2d4fb9bd237784971165"),
            hash(b"583bb3a6d1f8211d3fea3f29e3d8d6c77aba577f71091419ba9b2a89b80ad51e"),
            hash(b"f69ca63c3e0dd3c6ba09b8831cced8b0272dc904c053032df6cc33b69eaecb3b"),
            hash(b"4d672a1f2dd702ba0d71de0335bedae44cc507deee3e71d89ec76c7dada93b5f"),
            hash(b"1bc31aa32ad3e8bc0c7ba289567b682e503737c9f3c27edf69155dd11101da5b"),
            hash(b"409363e607ddbe3fbc6be45852fe346419917e85a041ba6657443c5672a00c0c"),
            hash(b"c6d486964965bc123a93b8695d55813af650bae8a1f21da0460e9446cbdc7546"),
            hash(b"0136ec43f5ce512d13466ccd897d39973cefa0358d2ebb0a6fa15dabeb4cbea3"),
            // The active staging quest before the Salgadora defence.
            hash(b"3efa6a339c59b388b64f62f51d5c1ba850a8fb952cd3408478ed4cdb27e34b2b"),
            hash(b"2499cbae32c26b754dc40eaec5ba104f016ee2a51288bd47bf04b1fa91d9de1c"),
            hash(b"346014718f0b1abfc8061d8d1943820e41a713328e5ecfa4a75cd4cf6d8c0bc4"),
        ],
    ),
    (
        "oteryn:quest.cradle_of_monsters",
        hash(b"d98235dfd100caf0c3e2b6ed5f32ba0181d5e1e4240e1a05f83d245c420c2935"),
        &[hash(
            b"7dea2265d3cec0c66895d8990255fe38c1ff760c157ef844045dbaa96077c0de",
        )],
    ),
    // Current main at e2750951e and the exact restored World route successors.
    (
        "oteryn:quest.authored.magic_sword_quest",
        hash(b"b4c39f0264af5ac1d290b16d312f3d836f016120b222155c52fecac8d9a3851a"),
        &[hash(
            b"be324e0177ccefdfb5275e84ebebcd7a420128b352aadb233b8a2508a6f72dcf",
        )],
    ),
    (
        "oteryn:quest.dark_trails_quest",
        hash(b"e1c0ccfd0bbbd1726853732d3110d9602e20ed7146c2d3dbb46f6c3ea1591dca"),
        &[
            hash(b"d5afbe8d80c2deea5f4b932f58c99c7fa9182eb792aa497fb136a36bdab21966"),
            // Before the Beggar King, Glooth brothers, Marvin, Jondrin, Barazbaz,
            // Sholley and Barnabas reward writers.
            hash(b"5c2476ba54f51d48561a7f56d31801d2b2faa3df4a4ffb8ffc7b778a9f8713be"),
        ],
    ),
    (
        "oteryn:quest.feaster_of_souls_quest",
        hash(b"7c08681102af71573c120d922e239bcc2670ca46bf255779feeb84bc715cece2"),
        &[hash(
            b"8acd6fe89881104501808fa833169fcd09e67d205bb507260ace598c0760fdb5",
        )],
    ),
    (
        "oteryn:quest.liquid_black_quest",
        hash(b"16616a5094151362eae58d3491cead712dd364dbf6a3198d79422e74e9ad3e57"),
        // liquid_black::retain_predecessor keeps the pre-seashell definition.
        &[hash(
            b"bc7dbd9fe4c0b359e6bbcb328266a29851425af32446b0b7e7894e5f0fdd6156",
        )],
    ),
    (
        "oteryn:quest.the_gravedigger_of_drefia_quest",
        hash(b"35fe5d0a0cff3a0feee0c14d2d1c8a81bc1c86a3f676a450a33903202d0c7586"),
        &[hash(
            b"08c3c13a5037239a0a9d19a9b41f8b4ac6846d4569fe74897edbd10bc36a50d2",
        )],
    ),
    // Captured from the production loader after the q115 Rookie Guard missions.
    (
        "oteryn:quest.the_rookie_guard_quest",
        hash(b"0373128ef770a231d36ab3adc6486b683a62cc32c0ec840414b0f8456d3d6a3b"),
        &[
            hash(b"ef7f1632d834279c820ee761bf579d8d9cccfd8605c3f24f20df90484b9de545"),
            hash(b"3228871815cf661480e977d2f8b776f5983d2a16bc116d3965f1a5d2917dc033"),
        ],
    ),
    (
        "oteryn:quest.troll_sabotage_quest",
        // Troll Sabotage movement adds transitions and preserves the existing track defaults.
        hash(b"65f7eb49763f25213fa73b3b7ae82981a70ceceb7b1394058dcb2f2cb499baef"),
        &[
            hash(b"d21062c47e89ef2ed8ce2a3a73c505a8e0e0beb710aeb3ed8d99af3d04f79d51"),
            hash(b"2f409e8112005dd200f7c6dcb80bbb77b756e32555b8acc0ce56f25c65d3bb7f"),
            TROLL_SABOTAGE_PRE_NPC,
        ],
    ),
    // Integrated review fixes retain saves from train 7c.
    (
        "oteryn:quest.an_uneasy_alliance_quest",
        hash(b"28030fb35dc81e1d7d0b1dcc2addacfa8e1315cf009a1f9e7b2a8f54b2e501b3"),
        &[hash(
            b"f070da81828f66fd12f5e724544bb8bed5d956eadb6f818154ad3780e74c6839",
        )],
    ),
    (
        "oteryn:quest.barbarian_test",
        hash(b"7f8db4205ce91e475802c2853de8ddd3cec2490a40e6b67561318e0cf7c5f303"),
        &[hash(
            b"b093eed3bfc25b81c1aff81ab93a2316ba426353ec608ff705f21b3bd410f1be",
        )],
    ),
    (
        "oteryn:quest.spike_task",
        hash(b"7b897e36d812c3d514522b6ab27fcbb2675797b7b90310147676d4802dc0ba76"),
        &[hash(
            b"c12845d762c4746acfaab241393bf105f12f09d2670d904760803a10e73b080f",
        )],
    ),
    (
        "oteryn:quest.the_ice_islands_quest",
        hash(b"8795c038873f036667b9c75335f73a80544b12e25fb72e7da15f90531c4e388d"),
        &[hash(
            b"2eb05dabef70f2009581381cb23fa2bd3c4cbd966b59dcc8fe36358587b0f9c0",
        )],
    ),
    (
        "oteryn:quest.adventurers_guild",
        hash(b"1ccc6851351d21c2d18943b259dbb017060607f9ab1421c4c36be4aadb4e9978"),
        &[hash(
            b"ae3b30a75e15f42fef0701e744bb27e91596aec92d794c9b969244d4668e7eae",
        )],
    ),
    (
        "oteryn:quest.adventures_of_galthen_quest",
        // Q115 adds the satchel clock and the fenced Iksupan/Yselda route tracks.
        hash(b"664dda1992adecc12904f9ec94773b4803b8bfb8a39f1b04e44a13b9c1d95b5c"),
        &[
            hash(b"97f814314ddbe2aa7ca889e426f88d64c8fc38f83ae1bb753ddd9c23f18923bf"),
            hash(b"610d37ee99a353c9a5cb00020f3d425e1e8fe72df4b585878968abfb559a6445"),
        ],
    ),
    // Captured by quest_definition_hashes on main 9295760b3 and the reviewed route definitions.
    (
        "oteryn:quest.factions",
        hash(b"16a0ebe1810d54cdaa467424e4e3f0ab02fa4a4b8a728d7aea33706c9957d738"),
        &[hash(
            b"2bcb10953ae9889273762889d224e7f8f6d2d91fcb100c6a74a033227134c210",
        )],
    ),
    (
        "oteryn:quest.authored.kingdom_of_kormarak_quest",
        hash(b"299da386ca452bd3715cefe2ff71405897dda80a5198e725f06596c4b0e1120c"),
        &[hash(
            b"2d7f93ccfa1ffea4e4e881645c2d031f52d4508348efd3ce863603c51f029553",
        )],
    ),
    (
        "oteryn:quest.authored.mastermind_potion_quest",
        hash(b"9de149d1bcedb6d2c7c7b06c20a7924e1f76646a913e680cce3962fbb8d7daa3"),
        &[hash(
            b"092155f83fe1b21c345c6f8a4b1eff439f42861a4eeaa0643a17f51cffd3a603",
        )],
    ),
    (
        "oteryn:quest.authored.mystery_of_the_valley_quest",
        hash(b"c2f0f0fdeb2d28b4a746e7117d844cb26dddc553f2c081b54df2b81815b040de"),
        &[hash(
            b"9262faea34889f6fa7f476319d0abf7fe0e51934d80cf77809d1b07ade66baa8",
        )],
    ),
    (
        "oteryn:quest.hunter_outfits_quest",
        hash(b"f1857cd86d557a97d58f8a180b0e8919ab24c5866bd61ab675f65780b435a42c"),
        &[hash(
            b"8fb20493f47ae0a1444ff5cb584e14d408b8b6435aabf0175c1118703ff43d6c",
        )],
    ),
    (
        "oteryn:quest.mad_mage_room_quest",
        hash(b"cfa1db835dd1b1ef55b513276870506dd0cf38587ee1667b32f8d062243486f6"),
        &[hash(
            b"bee52340c68d21b8b93951a9a6944572162e714538ca745766eb88414f5d630e",
        )],
    ),
    // Travelling Trader adds weekdays and item rules without changing saved stages.
    (
        "oteryn:quest.the_travelling_trader_quest",
        hash(b"b28f4899812529bf25b91ea2a4328732e5a831b4845686dbbf476a128e525250"),
        &[hash(
            b"27c1d5b7715b16e2a66dbd54e2a926f324e2b31e5198ef446bfc5f483eb58e1b",
        )],
    ),
    // Predecessors measured on main 3e0991642 with quest_definition_hashes.
    (
        "oteryn:quest.authored.venore_daily_tasks_quest",
        hash(b"4a3a65c5e76cb8e0b5cd57d6721cc5d1634d91bdeb7339a667485dc867c9ade7"),
        &[hash(
            b"ef8a4b6d2a00bac0fe4ac8db70d91b81ce31bc68c27924539079714bbdbe15e3",
        )],
    ),
    (
        "oteryn:quest.authored.voodoo_doll_quest",
        hash(b"ca164208efed0f55b22206e2fe29f6cf706c693f17d8c4f59d3b466df6f4faff"),
        &[hash(
            b"99642b43c08d8bba83b6eac982a1a0da4fd67c054dad406fd473c1645bb78721",
        )],
    ),
    (
        "oteryn:quest.authored.nomads_land_quest",
        hash(b"852db8606f6acf8a6d12e55c775a2f62a2eeac0594c6457af10ebb0f6b2e2325"),
        &[hash(
            b"84770d717573d6e6d48dc836dd6bea5d30330cc90b0e2e82e63ff29825735360",
        )],
    ),
    (
        "oteryn:quest.authored.hive_born_world_change",
        hash(b"8a8b041a8ac06324c70f4f7b197253ce64d3c8b6bbd46a0daaf4af9083ae480e"),
        &[hash(
            b"9db34a9d74b69bc46f47b39bfe3665cb009826d55cc02df1c5f9fee078fd12b6",
        )],
    ),
    (
        "oteryn:quest.dreamer_s_challenge_quest",
        hash(b"6419507bfce77447ba549c62db2375b230d24ccb5677828e4c6eb2ce058d232f"),
        &[hash(
            b"96bb73ad6a5a0e319707484af264d9d6ac48b3d7b5abdd767e7cdae115dc8d8c",
        )],
    ),
    (
        "oteryn:quest.ferumbras_ascension_quest",
        hash(b"69a1b3cfaa0d7f3b921da0ea7bb3bafd1de62a22e484e4c333541ba29c9b2a79"),
        &[
            hash(b"2c5453b476d04277fef5fcb9a0816805c039d3361eea70bf28ffda1846693c8f"),
            hash(b"e86e12f668231e6ff93181caf6bd34a4dde5b7d53b9bacff6bc4a44bd12fb464"),
        ],
    ),
    (
        "oteryn:quest.forgotten_knowledge_quest",
        hash(b"cbc0d3c2dfe847aa97daad45f4d322331ea90416ed774d5dddfc4cc7b4567281"),
        &[
            hash(b"4c96930f43d73c762b1f0e546c0f71aa11a24a504fbde760e03327b4e0db74ce"),
            hash(b"298abe628683287d3aa5939bb4769361cccfeb586946e8956daa886f9b37a51a"),
        ],
    ),
    (
        "oteryn:quest.forgotten_knowledge_quest",
        FORGOTTEN_KNOWLEDGE_Q115_TRAIN,
        &[FORGOTTEN_KNOWLEDGE_PREMIUM],
    ),
    (
        "oteryn:quest.grimvale_quest",
        GRIMVALE_INVESTIGATION_UNIT,
        &[
            hash(b"8485475de7287c1d16beffe6e14612fac04e2c8717c5c25ffb49012ea79d4de8"),
            hash(b"4fb22937877e3de361938b3dc7358b9bb98f799341987579ec56e4f54063a819"),
        ],
    ),
    (
        "oteryn:quest.grimvale_quest",
        GRIMVALE_ANCIENT_FEUD,
        &[GRIMVALE_PRE_ANCIENT_FEUD, GRIMVALE_SHAMAN_TREASURE_PIN],
    ),
    (
        "oteryn:quest.grimvale_quest",
        GRIMVALE_Q115_TRAIN,
        &[GRIMVALE_ANCIENT_FEUD],
    ),
    (
        "oteryn:quest.nightmare_outfits_quest",
        // Portable scene outputs succeed the staging Nightmare train definition.
        hash(b"94c713f65a98cab2f89310ad09ef462258c9c639dada43c302e423f46919fcb0"),
        &[
            hash(b"34b34208aeb0321bb2a60bb20de7521a3485153d0338c1e8b71269c22e836d9d"),
            hash(b"a124f146976b28bfedba9bf73d43e425fed9267ba60e7c23a523faba0bd11b38"),
            hash(b"dc94a505cae469502aacecb2886cf794f483a0a5082583c9c9fdf505f592bca2"),
            hash(b"63d6c648bcbc087f4277361c686926870b2df2c73d6570d3dd8ea13fbe7cabc1"),
        ],
    ),
    (
        "oteryn:quest.the_ape_city_quest",
        hash(b"3e8a82c701c48fb9e42db74edc6a0c3821b2f1e71dddf805b8d3553043dae44d"),
        &[
            hash(b"18884601e04fc41671d5b24abc67f63cc0cf234813bc1f967ab24297871d1e05"),
            // The authored route on main (c3ca2e8dc) keeps the same track defaults.
            hash(b"353191f4da997af50b1548bdd15276bfabf5f5f0a188f9720465d07ffd56c72f"),
        ],
    ),
    (
        "oteryn:quest.the_beginning_quest",
        hash(b"e7262552558e41f8213c5f4a8dd38f9b976f772606b06df3ba258b3fd545e0ec"),
        &[hash(
            b"2b72c6adf88ff455b53f305bc0f8f35912a8de6fd520222a26bfc0e574e93852",
        )],
    ),
    // Active quest definitions captured from main at 3e09916423181c795c829eca5e5414dde3f29a3e.
    (
        "oteryn:quest.dream_warrior_outfits_quest",
        hash(b"89294b60df026bb41c7f506035840b13ad6fc2d71e3a510d73242caf385bb9a0"),
        &[hash(
            b"549d02b6c708850ac156f8c1bda5211cae5ecf4b1cc4a12cf9e512278d4c191f",
        )],
    ),
    (
        "oteryn:quest.the_first_dragon_quest",
        hash(b"3a2bed41e189d53d5eb195530401b20a51e0635e0ae35c7ce4825d3ec0403755"),
        &[
            hash(b"4b8694d760896a03fd774cac416fb65bc82f3277affb5a2c208b6742789d431f"),
            hash(b"2000974093d7ce811040df0d025f3e725f0a624e5bb6f8c8fdccbda8c1e3dd66"),
        ],
    ),
    // Saved definitions from main at 3e099164 precede the Simon and Demon reward additions.
    (
        "oteryn:quest.deeper_fibula_quest",
        hash(b"525b4c15a0f707d9201bedf573ea32e6b17b335a9328b2db89b088c9ab84411d"),
        &[hash(
            b"cf4bbe71022ae339892baec90149fb287837d1ae9736cc70f4b27fdd7cb22088",
        )],
    ),
    (
        "oteryn:quest.demon_helmet_quest",
        hash(b"1b75daf7bd1219fec3fff46027cef7f6099d78b22782ac9b84cb54575c733cd4"),
        &[hash(
            b"d8dc7ff3be9461581bca7600168cf4ee5de64d90e1ff622e52cabd7309a06028",
        )],
    ),
    (
        "oteryn:quest.demon_oak",
        // The authored Demon Oak waves succeed the staging definition.
        hash(b"92fd5c588ad988a33bcd5712874c665d5e8d35ee0c05aa5057223d2c4cddaf4a"),
        &[
            hash(b"057ad49a3c234eed32bb2eec994e78225d67424ba67796d099844eaa3d454a8e"),
            hash(b"4a22d6fc365d36435dd7805abddc6c90fd88ac273cd39fb3d2f4aa98e5aa7201"),
        ],
    ),
    (
        "oteryn:quest.steal_from_thieves_quest",
        hash(b"dbbdbf24cc3bcfe2caefed06b1287254d035e4642998150e2bf909bb3784f94d"),
        &[hash(
            b"ba0a6aa9a34a16c8e56ae191d6af5fbe3ce07928fafbeb50fffeeaf97b4f2672",
        )],
    ),
    (
        "oteryn:quest.hot_cuisine_quest",
        hash(b"dd018f81fad8d5b44cf1731e9fb30e9d352e91f54fc9a1c73537e3e86963dc0d"),
        &[hash(
            b"d34cbfa3109adfc1d61e4ad871a88c097329b1510ed414d85dfbe8d590b5f4f2",
        )],
    ),
    (
        "oteryn:quest.hunting_for_tokens",
        hash(b"2d9c2d53f7ad233d907fd87905dd9686aa5ba0c7b170e9a365b9ec056cec4a4a"),
        &[hash(
            b"f68593b143c5de45970b3a2375e9264d9781bc7968f59cc67c218b4e66cd05b3",
        )],
    ),
    (
        "oteryn:quest.hydra_egg_quest",
        hash(b"c2247451fc15ba29360c581a59805205a6b8d3a606392342f1c99660cfdea6fa"),
        &[hash(
            b"78c0d4800b0094afbdf9a91ad444c7b8adbad1b2c6c5d8b3b48602837c69ffca",
        )],
    ),
    (
        "oteryn:quest.outfit_and_addon_quests",
        hash(b"f9785be106728cc026d6515c8e092eb08965d3d8e65bcb3a54f0816041a4d9dc"),
        &[
            hash(b"ce65daca1c0a3c499c3f23fe60ae01aeb517e1aaea4689022c055971de786e6f"),
            hash(b"bd44ba2f572315de58bc53958ee1bf398a7039ae5badf3e796017965d051f6c8"),
        ],
    ),
    (
        "oteryn:quest.outfit_and_addon_quests",
        OUTFITS_WITH_DREAM_WARDEN,
        &[OUTFITS_BEFORE_SHAMAN_ADDONS],
    ),
    (
        "oteryn:quest.giant_smithhammer_quest",
        hash(b"02d322ad993f1194f9b16fab996570c08b8d23b29d85d1cc39c19f1473e5c3e4"),
        &[
            hash(b"50bcf5c02dbbbd3a4ac6326dcd43ea563fa96fc8b1ca5d9274d3aa989a04d215"),
            hash(b"bc9a387b5eba43a87478e8016be9c36a86f4cf63a555ade6e4eefae403ca8ba8"),
        ],
    ),
    (
        "oteryn:quest.goblin_merchant_quest",
        hash(b"75ed65085049b76c051ac4d92a8af8d59a3d015fa4cf1c0a973d0c5287f661f2"),
        &[
            hash(b"6a7abf586d279cd807c0ebd03967cab2116fc3bb036e72072a9ac1fccf81129b"),
            hash(b"950746d5cd80d9fd1dd8844d03187fd0527f9c69b276f4aa2da4c70ae06e522f"),
        ],
    ),
    (
        "oteryn:quest.grave_danger_quest",
        hash(b"9f8957002452ecfe907a4be7430a5910db697ac88b74efe8dfaeab0dce568531"),
        &[
            hash(b"286f3e0a4fdaff0ae2a14494889fe2d3492c5bbd4d8668a4f9b2cdaa48e37e7e"),
            hash(b"6121b5603a681798d7e21ba2d8fddfb3a3479f7133f5672c824f6ea72cce87fe"),
            hash(b"9f3e5b1cb514d0aa4c8b475fd041fc61910791a53da2ce3ebd1cc80c9d31d2ab"),
            hash(b"43161afcc986695e8999938e3395de140ec57134c00b1e89bcbe0e640775b5a0"),
            hash(b"4fe40f437a6acad51a574510d5d0bcef6dd7476ff7b1bed9438cc6b88c222ffe"),
        ],
    ),
    (
        "oteryn:quest.hand_of_the_inquisition_outfits_quest",
        hash(b"2524a17ebf71ea5d741672793c0152ef2c7cde8a0e0d858b8c0a424a13426441"),
        &[
            hash(b"ee6c3e406da9bb800d0f73cd6fe71da5fd8064f3f0e66c3c6133de1e045ed529"),
            hash(b"6ce138c8d2d98d0869359e3a93c25e2053fe55fcd729a5dc9887fb0e76cd073e"),
            hash(b"e73c8c57b74a19a1da0b5e2172458951140b1774dc0b526222c8742a156245fc"),
        ],
    ),
    (
        "oteryn:quest.the_ancient_tombs_quest",
        hash(b"5a7765b1239512ce87772a6d2c366b9443cd5596969c7b52ff789d50db0d501a"),
        &[
            hash(b"4c3fff8d01302e1c6854af72abc7bc65d369e6874890557088a53844da2cbe14"),
            hash(b"8a188b5b0b564e34830783f89b5b1a24cc00eb29a1639495bdfb8a7124b584af"),
        ],
    ),
    // Beregar railway extends the quest without changing its existing tracks.
    (
        "oteryn:quest.the_hidden_city_of_beregar_quest",
        hash(b"70e24d0a3e8e76818595565d0d70a6240fbe5d3e289702ae81bb2150768f1397"),
        &[hash(
            b"13ef7e3cc56507083244f2bb908c697dedecf33824e781bc6ddf39bcfe94f74a",
        )],
    ),
    // Keep the Eclipse and Vampire Hunt saves, including saves from before the dust shortcut was removed.
    (
        "oteryn:quest.the_inquisition_quest",
        hash(b"072963573a04f538f1746de44e9e5f812079490e7dfbaab32ada96ab9a5717d8"),
        &[
            hash(b"6da59313e0183b50f65cb662b8b4b4eabb0b2a87cae044242c7c9587c1115ea8"),
            hash(b"8f43a82febdcd9b7fd7c9cd453b53a9b0a6b6de05273abd1d46c2414d562f48d"),
            hash(b"07b54f2106bcabfc742abf29a2cc09c4b271108a143d46685efae0ee52b151bd"),
            hash(b"50e57d828ac8398e9ba0f966bc1be0777a5640e49efc495b39af1ab16c4db8d4"),
            hash(b"655d26dbf3afa93c5dfc0e195d05b0150e0af298cf74935fa8494b0be895e3d5"),
            hash(b"e34698ec47856e1bf587a56de6c0ac3cdec9119108a4abad91c7a075c4ea73ca"),
            hash(b"895ecb3a0d429bd18ca8be0fc1da84d5c6439cfb6922ae9ecacafb151895ebfe"),
            hash(b"dae45f70cd8e05af9249684351d22d26a6458f29ec3be4f70f3d8645e90dbe52"),
        ],
    ),
    // The Nomad task and the Mina Losa exchange extend the live quest from main at 888210d08.
    // Q03 then places the timed Crystal Cathedral wall note after the quest commit.
    (
        "oteryn:quest.the_thieves_guild_quest",
        hash(b"a2e3b069b6005d6d045d784a662a7a48e30954355cc8d97af44f6b4f39926a5d"),
        &[
            hash(b"11c7dc44cf1e00ccd7e4073c3cc933f8de33985b5637959e18fd93f076ab4eac"),
            hash(b"33d25a33aa923a7ef18664d529e7dbfb87bef7a00a32cd696d5ffb4fefc5b616"),
        ],
    ),
    // The Ghostlands diary receipt extends existing Catacombs access saves from main at 888210d08.
    (
        "oteryn:quest.the_white_raven_monastery_quest",
        hash(b"8d80e0dd32a81d237326e103df7883482be51fe46297e42fe216861e51d4fd66"),
        &[hash(
            b"670719e1881e54cf19372252c332db10a3143382c420866f586bc16f6e23c53c",
        )],
    ),
    (
        "oteryn:quest.tibia_tales",
        hash(b"8d57876f51450399a161496c4b34d1ab16ccf7f57b3102302774cd5f05585e45"),
        &[hash(
            b"8d75517e41359a25abea653c8fd44fa5b4d2768c1470d9acaa9442b73f543065",
        )],
    ),
    (
        "oteryn:quest.tibia_tales",
        TIBIA_TALES_WITHOUT_ARITO_REFERRAL,
        &[TIBIA_TALES_TRAIN_SUCCESSOR],
    ),
    (
        "oteryn:quest.tibia_tales",
        TIBIA_TALES_WITH_ARITO_ENTRANCE,
        &[
            TIBIA_TALES_WITHOUT_ARITO_REFERRAL,
            TIBIA_TALES_WITH_LIONS_ROCK,
            TIBIA_TALES_WITH_PHYSICAL_JOURNEYS,
            TIBIA_TALES_WITH_ARITOS_TASK,
        ],
    ),
    (
        "oteryn:quest.tibia_tales",
        TIBIA_TALES_WITH_PHYSICAL_JOURNEYS,
        &[TIBIA_TALES_WITH_LIONS_ROCK],
    ),
    (
        "oteryn:quest.tibia_tales",
        TIBIA_TALES_WITH_ARITOS_TASK,
        &[TIBIA_TALES_WITH_PHYSICAL_JOURNEYS],
    ),
    // The native crypt and parcel extensions preserve saves from 3e0991642.
    (
        "oteryn:quest.too_hot_to_handle_quest",
        hash(b"c627413423f62a744b8e64eb1b46b4789b123683cb7247e3c1689157c0002be0"),
        &[
            hash(b"c37288dbe48d92cf0b1ba0bb0a108d5690393d564beed3775be9b55583e0f2ae"),
            hash(b"f61af94ff30ae403c700fe861ecc1282bd6eaeb5dd7e0bf9af0e596a0edd295d"),
        ],
    ),
    (
        "oteryn:quest.tower_defence_quest",
        hash(b"fd8a39997df088fbcbe3dd14aafb92bbd84280756eb3b1cee95c4c9bd04950f8"),
        &[hash(
            b"e83857acbdc70f0e3398417dd50fb1a0cae5d864dd580a6653dea645cd2f2a32",
        )],
    ),
    (
        "oteryn:quest.the_ice_islands_quest",
        hash(b"fdaedce30df4cf940d0022e341e5c0e9be4025a17564ae8f0fed960e350cfe4e"),
        &[
            hash(b"299b92c459921a7f30b4128518dc869fc7e7f6de3d50dbcf3be09ee05dcb44c0"),
            hash(b"026ddacf9e11904f68123efbfaf0f8b19337ad6fd717809e2bf18e426d30a0ae"),
        ],
    ),
    (
        "oteryn:quest.the_new_frontier_quest",
        hash(b"6aba631a049bcb9213d7192bcc98fcaf7c94ef7ce643c4c741c7f738f3e0a233"),
        &[
            NEW_FRONTIER_SOURCE_PIN,
            hash(b"cb5d7d7008e10821fc65677dec2475d278235b7f5c82ac1f99a2e615873b9e1c"),
        ],
    ),
    (
        "oteryn:quest.wayfarer_outfits_quest",
        hash(b"04f1928fb6d02943927358fc1e3947695680bc704e44afcbbbe5ac6548de194e"),
        &[hash(
            b"68a6045ea88cf241d8ec6f881245131a9076d8d423722544573e9c3b45dae42c",
        )],
    ),
    (
        "oteryn:quest.the_explorer_society_quest",
        hash(b"f51489994ea4f58e5ed3bd18de0a2120cb2852b8005a63eaee08ff86b4128fb1"),
        &[
            hash(b"eef6a0c9dfb1196d65489ccf8478febf6fe02a32cc3696cbe3b2f12a7eb63740"),
            hash(b"f303676654b1838969e71f6327afe356168855d601e5fb1c46a1605f9c62ce8a"),
        ],
    ),
    // Captured from the complete loader at 3e09916423181c795c829eca5e5414dde3f29a3e.
    (
        "oteryn:quest.the_paradox_tower_quest",
        hash(b"0d6ee6f5e6bf5651b9d3442f9e393f31d549bd6450c861bd94caf6fbbb3f5962"),
        &[
            hash(b"4fc6ffa2b309728ed9ee0e76381c1e6d20d618389b2e74bdd5b773cf108bdec5"),
            hash(b"3176623ca229a7e3d443e82077c9d162a7990607f78532e5601f801e1b26f3ff"),
        ],
    ),
    (
        "oteryn:quest.the_queen_of_the_banshees_quest",
        hash(b"32cdd6f504fc316133423cac07489eb9164f00ea9cd93e0c550eeb5efc66f488"),
        &[hash(
            b"678a96577e5535714661dd42a36a1fe44de1eafa146415a9d644d9aa96ede1b3",
        )],
    ),
    (
        "oteryn:quest.tibia_tales",
        hash(b"4bc3fe57d6e18a10a467d3944a6cbebcf592554d1ac35c7722db35973ddedd92"),
        &[
            hash(b"a8a3f3a72ac62a5e522cde7872023af874dd43e98dd02ea3f03edb11446d8835"),
            hash(b"8d75517e41359a25abea653c8fd44fa5b4d2768c1470d9acaa9442b73f543065"),
            hash(b"26da6d39754ac853af2a65436856b5b6f8b860dbdd5a5db4553b16fe2009ce4e"),
        ],
    ),
    (
        "oteryn:quest.an_uneasy_alliance_quest",
        hash(b"f070da81828f66fd12f5e724544bb8bed5d956eadb6f818154ad3780e74c6839"),
        &[hash(
            b"5bd6915a3824b432e3e312bbdca7d301065770ee64cda78a1d1bc925b88732f5",
        )],
    ),
    (
        "oteryn:quest.authored.asura_palace_quest",
        hash(b"62d74a5f6e7e7adc654a6c047016e22cbd440bc6c12bed9f9d2ba3b6b9e1298c"),
        &[
            hash(b"ccd2084c6a9fff8b9135ddba4a23810031a4469c1cad814a6d8576c9c96b3235"),
            hash(b"2e736ccb9483a27dc5d2b69ca4c4df36abd6f659c00654e5ca8760c2d5b8c6e5"),
            hash(b"cfee58077cc792a8e8360d96a51c5fae025a539009d3f82689121dfc20290ede"),
            hash(b"a807363e56c5966b6e3bba458b4e29151bbf31230de20d129e0864e13c795a53"),
            hash(b"f46458b071254e14908bea9b5f40d7924f6a3ca818e27c8961e01b35632d0518"),
            hash(b"7d2ff46451588dd3ff2352c5db743480e1511730cce8c4ffcdf10f716a1d7caa"),
        ],
    ),
    (
        "oteryn:quest.chayenne_realm",
        hash(b"cf99ff0b1b68f740343bc53faeff3928a1dd510b10b69f28a17c58c26f669a31"),
        &[hash(
            b"200ff087735610eda7ae1d765c08491c3508fbff97967865b6cba1a1045b9d10",
        )],
    ),
    (
        "oteryn:quest.authored.braindeath_quest",
        hash(b"8d8ea321374b01ddba4e073076959274c1d7d5bf03bb32d73240a50ec871c227"),
        &[hash(
            b"4e9b33f69585e0ce52302cfb0f018fd66c2864a6aec3259b2fc80757cf818940",
        )],
    ),
    (
        "oteryn:quest.authored.citizen_of_issavi_outfits_quest",
        hash(b"7a5d8ac354c809d1406bd86f2bb2738764c9d0643a19adfb0cde06f1da329783"),
        &[hash(
            b"312cde5287a319cb4039095c61013abaadfa04c2fc34016c634baa4270160222",
        )],
    ),
    (
        "oteryn:quest.barbarian_test",
        hash(b"18aa3b81e3b3462295a80b435696a7e9e66a739b0c26c199e6c0f1abbe6f89cb"),
        &[hash(
            b"036f08fefe3ff5f327c3801288be0dfae04987f4badfd00678a1db653490797b",
        )],
    ),
    (
        "oteryn:quest.battle_mage_outfits_quest",
        hash(b"a19162baec7e41dd0e4c5b3332819dce4dd6b8f4a2bb300cd5f14ab58c4aff90"),
        &[
            hash(b"292c00bd7c415835a998f3f249239c9b0b78d2f712bd8a347cb0759bfbdc81e8"),
            hash(b"5ad0bfbad1d580750ff170af788693571ddf9dcd7cd544a4a001c315e74f38b9"),
            hash(b"7e24a445ca8fc5bc5e3443dd38c23bafa6f01b4815b666a652291f36305a1edf"),
        ],
    ),
    (
        "oteryn:quest.ferumbras_ascension_quest",
        hash(b"2c5453b476d04277fef5fcb9a0816805c039d3361eea70bf28ffda1846693c8f"),
        &[hash(
            b"e86e12f668231e6ff93181caf6bd34a4dde5b7d53b9bacff6bc4a44bd12fb464",
        )],
    ),
    (
        "oteryn:quest.forgotten_knowledge_quest",
        hash(b"4c96930f43d73c762b1f0e546c0f71aa11a24a504fbde760e03327b4e0db74ce"),
        &[hash(
            b"298abe628683287d3aa5939bb4769361cccfeb586946e8956daa886f9b37a51a",
        )],
    ),
    (
        "oteryn:quest.the_ice_islands_quest",
        hash(b"b31bab1af5526262b5b0590cf13b3b99947d18fe0d40ff1fbbbf24189199fdea"),
        &[
            hash(b"825a74759b817bb6d3bf39bfb339748ef62a5e30d96d5d0e2b93022734a71a6f"),
            hash(b"299b92c459921a7f30b4128518dc869fc7e7f6de3d50dbcf3be09ee05dcb44c0"),
        ],
    ),
    (
        "oteryn:quest.the_secret_library_quest",
        hash(b"22db0b0b39a6a299def5ea0466fd0def68f98d9ccba6e209ae2108ecefec0a6b"),
        &[hash(
            b"8d54b990bfdaf4e00123a18a7132517508dd920b997598f996419bbbb25ca008",
        )],
    ),
    // q115 train 6 pie writers; measured with quest_definition_hashes on staging 831da7fd
    // (active) and on 8c78f7e402, the staging definition before train 6.
    (
        "oteryn:quest.what_a_foolish_quest",
        hash(b"f3d6ef6be52ec3bd40680814d024066fa4d9d7ac675b75fe733b82c492dadb1d"),
        &[hash(
            b"aac6f37be0dff0e8d60321d043d09fc82b3553b76ba6eaee94aff096f3649850",
        )],
    ),
];

pub(super) const DRAGON_CORPSE_PREDECESSOR: (&str, DefinitionHash) = (
    "oteryn:quest.dragon_corpse_quest",
    hash(b"ba645250c7b9827e710e57059c40e56ba56c1950c76433932125927c670b2f06"),
);

// Main at 3e09916423 before the donor routes attached new tracks and transitions.
const SOURCE_ROUTE_PREDECESSORS: &[(&str, DefinitionHash)] = &[
    (
        "oteryn:quest.captain_iglues_treasure_quest",
        hash(b"fb2d072d598f8543e7007e182645ef920900cb1b413e99aa2f114bf43a300477"),
    ),
    (
        "oteryn:quest.cave_explorer_outfits_quest",
        hash(b"9f18e63d91bb37882efd544b61e2d14dde49dc6b04422a006049aba3dc3f3c6c"),
    ),
    (
        "oteryn:quest.chayenne_realm",
        hash(b"245b1686c81a2abef73c1525e7ed55e6fc628ea056d9da81963b962f59f69a08"),
    ),
    (
        "oteryn:quest.children_of_the_revolution_quest",
        hash(b"e91b65cb6e0a69e9b4473bb83db970a115bd631acbfae34b7a7e5f8d740e52c2"),
    ),
    (
        "oteryn:quest.crystal_wand_quest",
        hash(b"84012a12a60d5371070c5fea63caf66af7b05807b9f3d36a6c8d77a7cfeea557"),
    ),
    DRAGON_CORPSE_PREDECESSOR,
    (
        "oteryn:quest.spike_task",
        hash(b"056a2e30ee5ff71b52331a31967a02804df035b2f8b0befe321d8869809829bb"),
    ),
    (
        "oteryn:quest.spike_task",
        hash(b"3f03edd9b13bd48938ee76a9644e0c1f0acbe2528199ca6d0f3811202177ac7f"),
    ),
    // Before the five-nest cap.
    (
        "oteryn:quest.spike_task",
        hash(b"13cd4ab4d17a41fd0cb172ad4603145063f3b649ad0d971cf2215220198cdb02"),
    ),
    // Five-nest cap before legacy report recovery.
    (
        "oteryn:quest.spike_task",
        hash(b"faa7ff22960c832126327a8d5f696fc32298fe8352d67e0cc6969dd5b6c1cc56"),
    ),
    // Main afb49efefe2978a8 before the skull journey added new transitions.
    (
        "oteryn:quest.unnatural_selection_quest",
        hash(b"6143e0af775791216c91763ca6ad944051c5000aa610ebd1a30b9d2c0d99e7c1"),
    ),
];

const BIGFOOT: &str = "oteryn:quest.bigfoot_s_burden_quest";
const BIGFOOT_DAILY_PIN: DefinitionHash =
    hash(b"df8620ae335fac321af2ba24877b93a4dd7ba4b410285246f243446e96d1baaf");
const DANGEROUS_DEPTHS: &str = "oteryn:quest.dangerous_depths_quest";
const DANGEROUS_DEPTHS_DAILY_PIN: DefinitionHash =
    hash(b"1f206ab405b56a5c5bf53cd78dd1759399a4eefecc03b396812a00e7ea7f2110");
/// The Gnomus ordnance escort adds its tracks after the daily pin.
const DANGEROUS_DEPTHS_PRE_ESCORT: DefinitionHash =
    hash(b"44415f9239f0ff9b90d2b9b99436c4bcd8a8b53c9dc12bcc00bf849d6d275863");
const BIGFOOT_CRYSTAL_PACKAGES: &str =
    "oteryn:quest-progress/bigfoot-daily/crystal-packages-opened";
const REGIONAL_HUNT_PIN: DefinitionHash =
    hash(b"8258efcb98b85612008651c44718c938f2f441eaaebd30ec4ce8883ee8de0f99");
const REGIONAL_HUNT_NPC_PIN: DefinitionHash =
    hash(b"34f99d4f5307560cceb0221e943d498ef2727242dcffbeef18fc22b5052b63f6");
// Payback Time added three transitions over existing tracks. The Zalamon Wrath opening and
// crate rows then dropped their Premium gate (Crystal zalamon.lua has none); measured with
// quest_definition_hashes, the NPC rule pin is unchanged.
const WRATH_PIN: DefinitionHash =
    hash(b"94d55a22bc0ef6116c81a4bfb86cab5a1d8e69c11f0a81eec0464bf2702f78ab");
const WRATH_BEFORE_ZALAMON_PREMIUM: DefinitionHash =
    hash(b"256a27adb0005f131a32656c35fe4f4fc5fb84fc24bf0480d122c6ea76edaa8d");
const WRATH_NPC_PIN: DefinitionHash =
    hash(b"23f754285625228422afc6e6465e7d68adde04fa1c91e2ab47037586e6719b8a");

const SPIKE_MERGED_PIN: DefinitionHash =
    hash(b"4882256357664b3fb934eaed28527802aab62faec37084f65f4e6d6daa840193");

// Exact daily successors and predecessor pins captured with quest_definition_hashes.
const DAILY_PREDECESSORS: &[GameplayPredecessors] = &[
    (
        BIGFOOT,
        BIGFOOT_DAILY_PIN,
        &[
            hash(b"0c8dd2347c67d09d85b1ed585625845e70e390a68b1a4b355b8a6684e4da1f2c"),
            hash(b"91fe6ba3798095b75eed90c90ed2db0985dae1549dd4923ccc53d070f31fe542"),
            hash(b"5ec0c3c6eb10e5876e39fd742b9fa39905980b2d81cea8077116aef91f873258"),
        ],
    ),
    (
        DANGEROUS_DEPTHS,
        DANGEROUS_DEPTHS_DAILY_PIN,
        &[
            hash(b"0e54cafb1c5ad445756bf3046d5e08a0f3f081cf0d73672908e927cc795a6e87"),
            hash(b"b19e1d3f99ecdaf123501f7ba3a54ca184be811b7e4e6a9f8c6f3307f32a0acb"),
            hash(b"7fa750757e1538451eef088596b846c0bd4369b78b40a0c57efdbcb047ee6830"),
            DANGEROUS_DEPTHS_PRE_ESCORT,
        ],
    ),
    (
        "oteryn:quest.spike_task",
        SPIKE_MERGED_PIN,
        &[
            hash(b"fd220c834746b9f5fcdcfd205fa1bfe7321f64e78706f960704c68ed6ce4244d"),
            hash(b"41121c36d67fa82a086a22ec4caa7b1811ece87bfd6c13552210032dbc357de8"),
            hash(b"5a2063fae29f95f46a05fb17185d0f836cdbbec830f73556f48600dc99527b1e"),
            hash(b"056a2e30ee5ff71b52331a31967a02804df035b2f8b0befe321d8869809829bb"),
        ],
    ),
];

pub(super) fn retain_source_route_predecessors(catalogue: &mut QuestStateCatalogue) {
    for &(quest, saved) in SOURCE_ROUTE_PREDECESSORS {
        if catalogue
            .definition_hash(quest)
            .is_some_and(|current| current != saved)
        {
            catalogue
                .predecessors
                .entry(quest.into())
                .or_default()
                .push(NpcDefinitionPredecessor {
                    hash: saved,
                    defaults: Default::default(),
                });
        }
    }
}

// Published by the production loader on main at 95e63dc1c, before Dread Lord.
pub(super) const BROTHERHOOD_BEFORE_DREAD_LORD: DefinitionHash =
    hash(b"4269816e523e2daa58821cadf770d45b98da24e8d149800499f151904dee2905");

// The pkq2 Tibia Tales and Cursed Crystal source cohorts extend this successor.
const TIBIA_TALES_TRAIN_SUCCESSOR: DefinitionHash =
    hash(b"08ddd97de427afb52741eacdef7781de95f438f5a86a88915d484b447e885db7");
const TIBIA_TALES_WITHOUT_ARITO_REFERRAL: DefinitionHash =
    hash(b"3e47096ea96ec29008c3666724672aeea3489bcd8e02ce3131c5be0a2837f05f");
// Captured from the production loader after adding Spider Cult and Jack on Lion's Rock.
const TIBIA_TALES_WITH_PHYSICAL_JOURNEYS: DefinitionHash =
    hash(b"7ec129cef0ae11103d4a1f10606771fba84890f6b9b68ced98457323083b3738");

const FORGOTTEN_KNOWLEDGE_PREMIUM: DefinitionHash =
    hash(b"574ac9da5dbd660644de67c2c22bd2c21e4314612322b3b2c1c4e942878bbd3d");

const TIBIA_TALES_WITH_LIONS_ROCK: DefinitionHash =
    hash(b"97df564833d439d17ea75888b3cafc53c7551b489aa52f58b2dc4640f8c38362");

// q115 train 2 adds Arito's task to the physical journeys, measured with
// quest_definition_hashes on the train merged with origin/staging 9a08f65d7a.
const TIBIA_TALES_WITH_ARITOS_TASK: DefinitionHash =
    hash(b"2b5ae2fa3f6196d1708ab4d839b174a1f673636f85b84516ce5c860d748779c3");

// q115 train 3 adds the default-zero Arito entrance track and the Nomads Land
// callbacks to staging's Physical Journeys definition. Measured without the
// hidden-threats and fountain additions (tibia_tales_before_fountain) on train 3
// merged with origin/staging 1ba2acf1cc.
const TIBIA_TALES_WITH_ARITO_ENTRANCE: DefinitionHash =
    hash(b"c41bc0c269af7991629083436ab30d0f38edb3f6269466683616e1d90a80b15e");

// Exact successors captured from the integrated production loader. The unit
// hashes remain valid predecessors for their own quest.
const CONTENT_TRAIN_SUCCESSORS: &[(&str, DefinitionHash, DefinitionHash)] = &[
    (
        "oteryn:quest.dreamer_s_challenge_quest",
        hash(b"6419507bfce77447ba549c62db2375b230d24ccb5677828e4c6eb2ce058d232f"),
        hash(b"4e701f2f9b66ca58b590d8a09ef2ee0025b2189c8d5f905d77869d215ea78f46"),
    ),
    (
        "oteryn:quest.dreamer_s_challenge_quest",
        hash(b"6419507bfce77447ba549c62db2375b230d24ccb5677828e4c6eb2ce058d232f"),
        hash(b"143bd41a54e12d4891dbd4ae49ec522be861f69474b6f187590303849591d4bd"),
    ),
    (
        "oteryn:quest.nightmare_outfits_quest",
        hash(b"94c713f65a98cab2f89310ad09ef462258c9c639dada43c302e423f46919fcb0"),
        hash(b"908b0b91d555489fafeab52dda2bb65a3d39be08634cd743037511aecd429e0b"),
    ),
    // q115 train 5 on origin/staging 5e34835c38: the New Frontier unit pins resolve to
    // the train 5 authored and native successors; the train 2 pins stay predecessors.
    (
        "oteryn:quest.the_new_frontier_quest",
        hash(b"6aba631a049bcb9213d7192bcc98fcaf7c94ef7ce643c4c741c7f738f3e0a233"),
        NEW_FRONTIER_TRAIN5_PIN,
    ),
    (
        "oteryn:quest.the_new_frontier_quest",
        hash(b"61034f9e3365c8817d659f8ffa59a0f21e404d2a41dfc6099a48a5cedd71018f"),
        NEW_FRONTIER_TRAIN5_NATIVE_PIN,
    ),
    (
        "oteryn:quest.the_new_frontier_quest",
        hash(b"6aba631a049bcb9213d7192bcc98fcaf7c94ef7ce643c4c741c7f738f3e0a233"),
        NEW_FRONTIER_TRAIN5_NATIVE_PIN,
    ),
    (
        "oteryn:quest.dreamer_s_challenge_quest",
        hash(b"6419507bfce77447ba549c62db2375b230d24ccb5677828e4c6eb2ce058d232f"),
        hash(b"677fdf20378514f21bac356f7d8b7630d94825ab5c1fe139df93fe0aff8b04b9"),
    ),
    // q115 train 4 merged with origin/staging 80f20ad88d: the Rookie Guard, First Dragon,
    // Inquisition and Cradle of Monsters unit pins resolve to the train 4 successor.
    (
        "oteryn:quest.the_rookie_guard_quest",
        hash(b"0373128ef770a231d36ab3adc6486b683a62cc32c0ec840414b0f8456d3d6a3b"),
        hash(b"e5ffcd743bed8ccf830c06f6fffdadd490bd3de6b0e79c0ed6ca1498c0af8028"),
    ),
    (
        "oteryn:quest.the_first_dragon_quest",
        hash(b"3a2bed41e189d53d5eb195530401b20a51e0635e0ae35c7ce4825d3ec0403755"),
        hash(b"560e2cb95ccf06be5cbc689445bf6f406f75da1b8ced23eb14692b496d0307fa"),
    ),
    (
        "oteryn:quest.the_inquisition_quest",
        hash(b"072963573a04f538f1746de44e9e5f812079490e7dfbaab32ada96ab9a5717d8"),
        hash(b"32c6df2fcc6c787e5ad5ed3d81457645cb9abf0a5a2c1906eec8efe278428820"),
    ),
    (
        "oteryn:quest.cradle_of_monsters",
        hash(b"d98235dfd100caf0c3e2b6ed5f32ba0181d5e1e4240e1a05f83d245c420c2935"),
        hash(b"4b1d176c7f4cc036a32acddc24739f3391a34823d06e14e62d223db0e6d5b7eb"),
    ),
    // q115 train 3 merged with origin/staging 1ba2acf1cc: the origin/staging pin and the
    // train 3 pin measured on origin/staging 9a08f65d7a resolve to the merged successor.
    (
        "oteryn:quest.dark_trails_quest",
        hash(b"e1c0ccfd0bbbd1726853732d3110d9602e20ed7146c2d3dbb46f6c3ea1591dca"),
        hash(b"e8ad9c29d505de4bd20e701932281d64e7620cbe5e16016192be72614df545d3"),
    ),
    (
        "oteryn:quest.dark_trails_quest",
        hash(b"5c2476ba54f51d48561a7f56d31801d2b2faa3df4a4ffb8ffc7b778a9f8713be"),
        hash(b"e8ad9c29d505de4bd20e701932281d64e7620cbe5e16016192be72614df545d3"),
    ),
    (
        "oteryn:quest.oramond_quest",
        hash(b"b60c33502c0462edd9c2db8ff0d85a7f5ba0c6e1665fc6616146073d0d45d0ed"),
        hash(b"ff7fa8f42593d417c8ae19fc00803787a9f6f11fca43564785ad9d6f6c234e9c"),
    ),
    (
        "oteryn:quest.oramond_quest",
        hash(b"0f34901db811a0f602cde082799c50916065f4f5ec69599a248ef0c0218c7491"),
        hash(b"ff7fa8f42593d417c8ae19fc00803787a9f6f11fca43564785ad9d6f6c234e9c"),
    ),
    // q115 train 2: the Waterskin of Mead memory-crystal route and Sven's refill
    // that keeps the mead success streak (Crystal 201189f8 npc/sven.lua:145-150).
    (
        "oteryn:quest.the_ice_islands_quest",
        hash(b"b31bab1af5526262b5b0590cf13b3b99947d18fe0d40ff1fbbbf24189199fdea"),
        hash(b"ecc550cc6a104ed087567a44323713533b933a7bddfe68369f50650736078fc9"),
    ),
    // q115 train 2 Oramond succeeds the train 1 pin (both measured with
    // quest_definition_hashes; the train 2 entry in GAMEPLAY_PREDECESSORS).
    (
        "oteryn:quest.oramond_quest",
        hash(b"0f34901db811a0f602cde082799c50916065f4f5ec69599a248ef0c0218c7491"),
        hash(b"b60c33502c0462edd9c2db8ff0d85a7f5ba0c6e1665fc6616146073d0d45d0ed"),
    ),
    // q115 train 2 Liquid Black succeeds the staging pre-seashell pin (the
    // train 2 entry in GAMEPLAY_PREDECESSORS keeps it as a predecessor).
    (
        "oteryn:quest.liquid_black_quest",
        hash(b"16616a5094151362eae58d3491cead712dd364dbf6a3198d79422e74e9ad3e57"),
        hash(b"11a364a8b8d6e5964222915c68d1328117781c9f52df866a673d480197fc7d43"),
    ),
    // The earlier Ice Islands unit pins also resolve to the train 2 Sven
    // successor; the New Frontier staging pin to the train 2 Horizons route.
    (
        "oteryn:quest.the_ice_islands_quest",
        hash(b"8795c038873f036667b9c75335f73a80544b12e25fb72e7da15f90531c4e388d"),
        hash(b"ecc550cc6a104ed087567a44323713533b933a7bddfe68369f50650736078fc9"),
    ),
    (
        "oteryn:quest.the_ice_islands_quest",
        hash(b"fdaedce30df4cf940d0022e341e5c0e9be4025a17564ae8f0fed960e350cfe4e"),
        hash(b"ecc550cc6a104ed087567a44323713533b933a7bddfe68369f50650736078fc9"),
    ),
    (
        "oteryn:quest.the_new_frontier_quest",
        hash(b"6aba631a049bcb9213d7192bcc98fcaf7c94ef7ce643c4c741c7f738f3e0a233"),
        NEW_FRONTIER_TRAIN2_PIN,
    ),
    // Santiago's scripted health lesson (quest train Q01).
    (
        "oteryn:quest.the_beginning_quest",
        hash(b"e7262552558e41f8213c5f4a8dd38f9b976f772606b06df3ba258b3fd545e0ec"),
        hash(b"b192b6a7b8470fcff0dd3385f370d569032e8a112d422493b316e83fd575af29"),
    ),
    // The Braindeath chamber guardian is admitted at its source placement.
    (
        "oteryn:quest.authored.braindeath_quest",
        hash(b"8d8ea321374b01ddba4e073076959274c1d7d5bf03bb32d73240a50ec871c227"),
        hash(b"b2da1b7f1a0fbae576e73040d557c11fa87fd0a9c0659f3f0d2a56e004f4273d"),
    ),
    // q115 Feaster of Souls rooms, levers and room-death credits. The q115 train 6 merge
    // with origin/staging 307fc909 adds the Zarganash callbacks (b1fc5f62f9a1, measured on
    // train 6 and on the merge); origin/staging's 522d59374b15 stays a predecessor.
    (
        "oteryn:quest.feaster_of_souls_quest",
        hash(b"7c08681102af71573c120d922e239bcc2670ca46bf255779feeb84bc715cece2"),
        hash(b"522d59374b1591140aefe1800fe65ea0de74a5395f9ce1be29cffeddfa96fa31"),
    ),
    (
        "oteryn:quest.feaster_of_souls_quest",
        hash(b"7c08681102af71573c120d922e239bcc2670ca46bf255779feeb84bc715cece2"),
        hash(b"b1fc5f62f9a1ab7663b0867d5fceb4492877088aaf8baff3e9ebd49a8ce23d68"),
    ),
    // q115 train 6 Thieves Guild additions (measured on train 6 and on the merge with
    // origin/staging 307fc909); the unit pin is origin/staging's definition.
    (
        "oteryn:quest.the_thieves_guild_quest",
        hash(b"a2e3b069b6005d6d045d784a662a7a48e30954355cc8d97af44f6b4f39926a5d"),
        hash(b"632f9b025884357dcf04ca7b00eea6107ba26b5d2a3f30bafab004e346a9ed47"),
    ),
    // q115 train 6 chosen-route bindings (measured on train 6 and on the merge with
    // origin/staging 307fc909); the unit pin is origin/staging's definition.
    (
        "oteryn:quest.authored.magic_sword_quest",
        hash(b"b4c39f0264af5ac1d290b16d312f3d836f016120b222155c52fecac8d9a3851a"),
        hash(b"efab3f436bf9e057abea6398856d6964671f4bdbdcb48d1ac830e91e2dba6ce7"),
    ),
    (
        "oteryn:quest.forgotten_knowledge_quest",
        hash(b"cbc0d3c2dfe847aa97daad45f4d322331ea90416ed774d5dddfc4cc7b4567281"),
        FORGOTTEN_KNOWLEDGE_PREMIUM,
    ),
    // Content train 3 Dark Trails: the pollen hand-in closes the Powder of the Stars track.
    (
        "oteryn:quest.oramond_quest",
        hash(b"0f34901db811a0f602cde082799c50916065f4f5ec69599a248ef0c0218c7491"),
        hash(b"b60c33502c0462edd9c2db8ff0d85a7f5ba0c6e1665fc6616146073d0d45d0ed"),
    ),
    (
        "oteryn:quest.hero_of_rathleton_quest",
        HERO_OF_RATHLETON_PRE_NPC,
        HERO_OF_RATHLETON_SHARED_TRIALS,
    ),
    (
        "oteryn:quest.mad_mage_room_quest",
        hash(b"cfa1db835dd1b1ef55b513276870506dd0cf38587ee1667b32f8d062243486f6"),
        hash(b"6d5f8a2f8c0f362b64b94a955a9a6865bf621280db4f0d3a050c73a1cdfb0f1f"),
    ),
    (
        "oteryn:quest.an_uneasy_alliance_quest",
        hash(b"f070da81828f66fd12f5e724544bb8bed5d956eadb6f818154ad3780e74c6839"),
        hash(b"28030fb35dc81e1d7d0b1dcc2addacfa8e1315cf009a1f9e7b2a8f54b2e501b3"),
    ),
    (
        "oteryn:quest.barbarian_test",
        hash(b"18aa3b81e3b3462295a80b435696a7e9e66a739b0c26c199e6c0f1abbe6f89cb"),
        hash(b"7f8db4205ce91e475802c2853de8ddd3cec2490a40e6b67561318e0cf7c5f303"),
    ),
    (
        "oteryn:quest.the_ice_islands_quest",
        hash(b"fdaedce30df4cf940d0022e341e5c0e9be4025a17564ae8f0fed960e350cfe4e"),
        hash(b"8795c038873f036667b9c75335f73a80544b12e25fb72e7da15f90531c4e388d"),
    ),
    (
        "oteryn:quest.the_ice_islands_quest",
        hash(b"b31bab1af5526262b5b0590cf13b3b99947d18fe0d40ff1fbbbf24189199fdea"),
        hash(b"8795c038873f036667b9c75335f73a80544b12e25fb72e7da15f90531c4e388d"),
    ),
    (
        "oteryn:quest.adventurers_guild",
        hash(b"1ccc6851351d21c2d18943b259dbb017060607f9ab1421c4c36be4aadb4e9978"),
        hash(b"5bfe56aaa563b7f3a693c6d756ba896d255591b6bb0469232b0ba5879afa2371"),
    ),
    (
        "oteryn:quest.chayenne_realm",
        hash(b"cf99ff0b1b68f740343bc53faeff3928a1dd510b10b69f28a17c58c26f669a31"),
        hash(b"e40fa310dc8cd91bb54565b8a89f0b41e059078b7e894254b127da1b5a6555b0"),
    ),
    (
        "oteryn:quest.the_explorer_society_quest",
        hash(b"f51489994ea4f58e5ed3bd18de0a2120cb2852b8005a63eaee08ff86b4128fb1"),
        hash(b"8f1ce13eddc54f2daf4784a11892b7647d4367e4ce60a93a0a6897a514314aa9"),
    ),
    (
        "oteryn:quest.authored.nomads_land_quest",
        hash(b"852db8606f6acf8a6d12e55c775a2f62a2eeac0594c6457af10ebb0f6b2e2325"),
        hash(b"fca492eb36c2318f4633a8aae3d68b6e32e5943b2717ddfee7933fe6857dfd4f"),
    ),
    // Umar's passage extends the published Factions definition.
    (
        "oteryn:quest.factions",
        hash(b"16a0ebe1810d54cdaa467424e4e3f0ab02fa4a4b8a728d7aea33706c9957d738"),
        hash(b"e0fd8a81ef902c0c37a31b2ad4e1cf4cd011d2e95bd45c1f4f0844c154b341b6"),
    ),
    (
        "oteryn:quest.ferumbras_ascension_quest",
        hash(b"69a1b3cfaa0d7f3b921da0ea7bb3bafd1de62a22e484e4c333541ba29c9b2a79"),
        hash(b"e612ad0f379b601b86b10d7c2b46d8e8ac7ce64c828cc12c5e4d686b9bf49620"),
    ),
    (
        "oteryn:quest.forgotten_knowledge_quest",
        hash(b"cbc0d3c2dfe847aa97daad45f4d322331ea90416ed774d5dddfc4cc7b4567281"),
        hash(b"2c3b037dd13d724ea7b0371afc5756318c94d91285bfc6620aa710bb3005899f"),
    ),
    (
        "oteryn:quest.giant_smithhammer_quest",
        hash(b"02d322ad993f1194f9b16fab996570c08b8d23b29d85d1cc39c19f1473e5c3e4"),
        hash(b"4242553063eec3ce16dd533c848c3f6a5cd716943b713c53a713ff42d8c80ce1"),
    ),
    (
        "oteryn:quest.giant_smithhammer_quest",
        hash(b"50bcf5c02dbbbd3a4ac6326dcd43ea563fa96fc8b1ca5d9274d3aa989a04d215"),
        hash(b"4242553063eec3ce16dd533c848c3f6a5cd716943b713c53a713ff42d8c80ce1"),
    ),
    (
        "oteryn:quest.goblin_merchant_quest",
        hash(b"75ed65085049b76c051ac4d92a8af8d59a3d015fa4cf1c0a973d0c5287f661f2"),
        hash(b"52f34079861497c5687b92fc1b02cc48bfd5072af466ca308c112c946c25f81f"),
    ),
    (
        "oteryn:quest.goblin_merchant_quest",
        hash(b"6a7abf586d279cd807c0ebd03967cab2116fc3bb036e72072a9ac1fccf81129b"),
        hash(b"52f34079861497c5687b92fc1b02cc48bfd5072af466ca308c112c946c25f81f"),
    ),
    (
        "oteryn:quest.grave_danger_quest",
        hash(b"9f8957002452ecfe907a4be7430a5910db697ac88b74efe8dfaeab0dce568531"),
        hash(b"d1cdf6655a94744e239e485b9051f8e7d073be20d228a64e2fd1e19eda40840a"),
    ),
    (
        "oteryn:quest.forgotten_knowledge_quest",
        hash(b"cbc0d3c2dfe847aa97daad45f4d322331ea90416ed774d5dddfc4cc7b4567281"),
        FORGOTTEN_KNOWLEDGE_Q115_TRAIN,
    ),
    (
        "oteryn:quest.forgotten_knowledge_quest",
        hash(b"4c96930f43d73c762b1f0e546c0f71aa11a24a504fbde760e03327b4e0db74ce"),
        FORGOTTEN_KNOWLEDGE_Q115_TRAIN,
    ),
    (
        "oteryn:quest.grimvale_quest",
        GRIMVALE_ANCIENT_FEUD,
        GRIMVALE_Q115_TRAIN,
    ),
    (
        "oteryn:quest.grimvale_quest",
        GRIMVALE_INVESTIGATION_UNIT,
        GRIMVALE_Q115_TRAIN,
    ),
    (
        "oteryn:quest.grimvale_quest",
        hash(b"ec073be1d536c213bf81c914202b663a7f862ae7f78316fd97053173e3127823"),
        hash(b"a12ba535924a59362bc81815385cc2164cd29b0a666f71c94340ff98a5a3970d"),
    ),
    (
        "oteryn:quest.hunting_for_tokens",
        hash(b"2d9c2d53f7ad233d907fd87905dd9686aa5ba0c7b170e9a365b9ec056cec4a4a"),
        hash(b"2deb412a6f973a5c88e2915f18ca00b092cefb50ca825ac4fc3169759e19ef21"),
    ),
    (
        "oteryn:quest.grimvale_quest",
        hash(b"8485475de7287c1d16beffe6e14612fac04e2c8717c5c25ffb49012ea79d4de8"),
        hash(b"a12ba535924a59362bc81815385cc2164cd29b0a666f71c94340ff98a5a3970d"),
    ),
    (
        "oteryn:quest.hydra_egg_quest",
        hash(b"c2247451fc15ba29360c581a59805205a6b8d3a606392342f1c99660cfdea6fa"),
        hash(b"ae002be99d3196b93a23087bd929766e6160482da9fc3f36e054d91e5acc32e6"),
    ),
    (
        "oteryn:quest.hydra_egg_quest",
        hash(b"78c0d4800b0094afbdf9a91ad444c7b8adbad1b2c6c5d8b3b48602837c69ffca"),
        hash(b"ae002be99d3196b93a23087bd929766e6160482da9fc3f36e054d91e5acc32e6"),
    ),
    (
        "oteryn:quest.outfit_and_addon_quests",
        hash(b"f9785be106728cc026d6515c8e092eb08965d3d8e65bcb3a54f0816041a4d9dc"),
        OUTFITS_BEFORE_SHAMAN_ADDONS,
    ),
    (
        "oteryn:quest.outfit_and_addon_quests",
        hash(b"f9785be106728cc026d6515c8e092eb08965d3d8e65bcb3a54f0816041a4d9dc"),
        OUTFITS_WITH_DRUID_GRIFFINCLAW,
    ),
    (
        "oteryn:quest.outfit_and_addon_quests",
        OUTFITS_WITH_DREAM_WARDEN,
        OUTFITS_WITH_DRUID_GRIFFINCLAW,
    ),
    // q115 Queen of the Banshees adds the fourth seal; measured on #4030.
    (
        "oteryn:quest.the_queen_of_the_banshees_quest",
        hash(b"32cdd6f504fc316133423cac07489eb9164f00ea9cd93e0c550eeb5efc66f488"),
        hash(b"63cba0e4ca19cd51b1619cd4a5e05d7148e7dc214eea2ba856005a36b4b8b928"),
    ),
    (
        "oteryn:quest.outfit_and_addon_quests",
        hash(b"f9785be106728cc026d6515c8e092eb08965d3d8e65bcb3a54f0816041a4d9dc"),
        OUTFITS_WITH_DREAM_WARDEN,
    ),
    (
        "oteryn:quest.the_ape_city_quest",
        hash(b"3e8a82c701c48fb9e42db74edc6a0c3821b2f1e71dddf805b8d3553043dae44d"),
        hash(b"36a42b73db21b6e58303c3f613656d1c9d78f8bf741152d68dc14f9d71ecaa31"),
    ),
    (
        "oteryn:quest.the_new_frontier_quest",
        hash(b"61034f9e3365c8817d659f8ffa59a0f21e404d2a41dfc6099a48a5cedd71018f"),
        hash(b"6aba631a049bcb9213d7192bcc98fcaf7c94ef7ce643c4c741c7f738f3e0a233"),
    ),
    (
        "oteryn:quest.the_new_frontier_quest",
        hash(b"6aba631a049bcb9213d7192bcc98fcaf7c94ef7ce643c4c741c7f738f3e0a233"),
        NEW_FRONTIER_AUTHORED_PIN,
    ),
    (
        "oteryn:quest.the_new_frontier_quest",
        hash(b"61034f9e3365c8817d659f8ffa59a0f21e404d2a41dfc6099a48a5cedd71018f"),
        NEW_FRONTIER_NATIVE_PIN,
    ),
    (
        "oteryn:quest.the_new_frontier_quest",
        hash(b"6aba631a049bcb9213d7192bcc98fcaf7c94ef7ce643c4c741c7f738f3e0a233"),
        NEW_FRONTIER_NATIVE_PIN,
    ),
    (
        "oteryn:quest.barbarian_test",
        hash(b"18aa3b81e3b3462295a80b435696a7e9e66a739b0c26c199e6c0f1abbe6f89cb"),
        hash(b"b093eed3bfc25b81c1aff81ab93a2316ba426353ec608ff705f21b3bd410f1be"),
    ),
    (
        "oteryn:quest.battle_mage_outfits_quest",
        hash(b"a19162baec7e41dd0e4c5b3332819dce4dd6b8f4a2bb300cd5f14ab58c4aff90"),
        BATTLE_MAGE_TRAIN_PIN,
    ),
    (
        "oteryn:quest.ferumbras_ascension_quest",
        hash(b"2c5453b476d04277fef5fcb9a0816805c039d3361eea70bf28ffda1846693c8f"),
        hash(b"e612ad0f379b601b86b10d7c2b46d8e8ac7ce64c828cc12c5e4d686b9bf49620"),
    ),
    (
        "oteryn:quest.forgotten_knowledge_quest",
        hash(b"4c96930f43d73c762b1f0e546c0f71aa11a24a504fbde760e03327b4e0db74ce"),
        hash(b"2c3b037dd13d724ea7b0371afc5756318c94d91285bfc6620aa710bb3005899f"),
    ),
    (
        "oteryn:quest.nightmare_outfits_quest",
        hash(b"dc94a505cae469502aacecb2886cf794f483a0a5082583c9c9fdf505f592bca2"),
        hash(b"63d6c648bcbc087f4277361c686926870b2df2c73d6570d3dd8ea13fbe7cabc1"),
    ),
    (
        "oteryn:quest.the_ice_islands_quest",
        hash(b"fdaedce30df4cf940d0022e341e5c0e9be4025a17564ae8f0fed960e350cfe4e"),
        ICE_ISLANDS_TRAIN_PIN,
    ),
    (
        "oteryn:quest.the_ice_islands_quest",
        hash(b"b31bab1af5526262b5b0590cf13b3b99947d18fe0d40ff1fbbbf24189199fdea"),
        ICE_ISLANDS_TRAIN_PIN,
    ),
    // Q115 Drefia port: ingredient, amphora and servant callbacks.
    (
        "oteryn:quest.the_gravedigger_of_drefia_quest",
        hash(b"35fe5d0a0cff3a0feee0c14d2d1c8a81bc1c86a3f676a450a33903202d0c7586"),
        hash(b"1eec06cf57bac242209652627a3c791a2978d73541ea6b874baf04c85a39a5e2"),
    ),
    // Sven preserves the streak without adding or changing any track defaults.
    (
        "oteryn:quest.the_ice_islands_quest",
        hash(b"8795c038873f036667b9c75335f73a80544b12e25fb72e7da15f90531c4e388d"),
        ICE_ISLANDS_WITH_SVEN_ROUND,
    ),
    (
        "oteryn:quest.the_ice_islands_quest",
        hash(b"fdaedce30df4cf940d0022e341e5c0e9be4025a17564ae8f0fed960e350cfe4e"),
        ICE_ISLANDS_WITH_SVEN_ROUND,
    ),
    (
        "oteryn:quest.the_ice_islands_quest",
        hash(b"b31bab1af5526262b5b0590cf13b3b99947d18fe0d40ff1fbbbf24189199fdea"),
        ICE_ISLANDS_WITH_SVEN_ROUND,
    ),
    (
        "oteryn:quest.the_rookie_guard_quest",
        hash(b"0373128ef770a231d36ab3adc6486b683a62cc32c0ec840414b0f8456d3d6a3b"),
        hash(b"c4b9cdca70ca0d3a9567c1eb5b95f151f877f15e1151d16aabb105fc0c6489c3"),
    ),
    (
        "oteryn:quest.the_secret_library_quest",
        hash(b"22db0b0b39a6a299def5ea0466fd0def68f98d9ccba6e209ae2108ecefec0a6b"),
        hash(b"e5f4033817cca4c9f267379f185fa7c6ed2f2ec755544abc132221dc9b49b0a2"),
    ),
    (
        "oteryn:quest.grimvale_quest",
        GRIMVALE_INVESTIGATION_UNIT,
        GRIMVALE_ANCIENT_FEUD,
    ),
    // Q115 secret-library port: falcon anteroom, the four bosses and the Oberon finale.
    (
        "oteryn:quest.the_secret_library_quest",
        hash(b"22db0b0b39a6a299def5ea0466fd0def68f98d9ccba6e209ae2108ecefec0a6b"),
        hash(b"fccf411202ebb611755a2198fd560bcf4aab2f25d70ab874d7403373e20714ac"),
    ),
    (
        "oteryn:quest.tibia_tales",
        TIBIA_TALES_WITHOUT_ARITO_REFERRAL,
        TIBIA_TALES_WITH_LIONS_ROCK,
    ),
    (
        "oteryn:quest.tibia_tales",
        TIBIA_TALES_WITHOUT_ARITO_REFERRAL,
        TIBIA_TALES_WITH_PHYSICAL_JOURNEYS,
    ),
    (
        "oteryn:quest.tibia_tales",
        TIBIA_TALES_WITHOUT_ARITO_REFERRAL,
        TIBIA_TALES_WITH_ARITOS_TASK,
    ),
    // The merged loader retains the old quest identities across these extensions.
    (
        "oteryn:quest.forgotten_knowledge_quest",
        hash(b"4c96930f43d73c762b1f0e546c0f71aa11a24a504fbde760e03327b4e0db74ce"),
        FORGOTTEN_KNOWLEDGE_PREMIUM,
    ),
    (
        "oteryn:quest.forgotten_knowledge_quest",
        hash(b"2c3b037dd13d724ea7b0371afc5756318c94d91285bfc6620aa710bb3005899f"),
        FORGOTTEN_KNOWLEDGE_PREMIUM,
    ),
    (
        "oteryn:quest.the_inquisition_quest",
        hash(b"072963573a04f538f1746de44e9e5f812079490e7dfbaab32ada96ab9a5717d8"),
        hash(b"4a94af602928fe9581150b4d1ace34719a0f5ba5f2ec7518d98c4dcdaad7513a"),
    ),
    (
        "oteryn:quest.spike_task",
        hash(b"7b897e36d812c3d514522b6ab27fcbb2675797b7b90310147676d4802dc0ba76"),
        SPIKE_MERGED_PIN,
    ),
];

fn is_content_train_successor(
    quest: &str,
    current: DefinitionHash,
    active: Option<DefinitionHash>,
) -> bool {
    CONTENT_TRAIN_SUCCESSORS
        .iter()
        .any(|&(owner, unit, train)| owner == quest && unit == current && active == Some(train))
}

fn is_successor(quest: &str, current: DefinitionHash, active: Option<DefinitionHash>) -> bool {
    active == Some(current)
        || (quest == "oteryn:quest.tibia_tales"
            && current != TIBIA_TALES_WITH_ARITO_ENTRANCE
            && (active == Some(TIBIA_TALES_WITH_ARITO_ENTRANCE)
                || active == Some(TIBIA_TALES_WITHOUT_ARITO_REFERRAL)
                || active == Some(TIBIA_TALES_WITH_LIONS_ROCK)
                || active == Some(TIBIA_TALES_WITH_PHYSICAL_JOURNEYS)
                || active == Some(TIBIA_TALES_WITH_ARITOS_TASK)
                || (current != TIBIA_TALES_WITHOUT_ARITO_REFERRAL
                    && active == Some(TIBIA_TALES_TRAIN_SUCCESSOR))))
        || is_content_train_successor(quest, current, active)
}

// Exact successors and predecessors captured with quest_definition_hashes.
const AUTHORED_GAMEPLAY_PREDECESSORS: &[(&str, DefinitionHash, &[DefinitionHash])] = &[
    (
        "oteryn:quest.bored_mini_world_change",
        // S2 port B adds Wyda's herb exchange stages. The previous pin is
        // origin/staging 831da7fde1's, both measured from the embedded loader.
        hash(b"fdd442fa935b131c13ee941c9f04b7fcf879c8a3f9c401e41e33832351a72dcf"),
        &[hash(
            b"466517d30eb08ef8585399bfef3090383021881d877adecb80979ea170ddf2f1",
        )],
    ),
    (
        "oteryn:quest.dreamer_s_challenge_quest",
        hash(b"143bd41a54e12d4891dbd4ae49ec522be861f69474b6f187590303849591d4bd"),
        &[
            hash(b"4e701f2f9b66ca58b590d8a09ef2ee0025b2189c8d5f905d77869d215ea78f46"),
            hash(b"d9f7983887d6fe88e17feca78c394ba5bdbd358eb77dd00fad82c35ac9a11e93"),
        ],
    ),
    (
        "oteryn:quest.the_hidden_city_of_beregar_quest",
        hash(b"6ba94a7185882e44da42213cd0c4ada6630f9ca4060106776cedc0065cb63094"),
        &[
            hash(b"ebf790dcfb1855c9d5989e05a606c6739caca2452df47e0c2a39e1f9995fbc78"),
            hash(b"2e1b1c2253aac7b8236bfcff1a28746ee8814c0b9504e49c19f0f800f3b5775f"),
        ],
    ),
    (
        "oteryn:quest.authored.20_years_a_cook_quest",
        // q115 train 2 merged with origin/staging 9a08f65d7a.
        hash(b"a5cce1401fc0a9cd44e5ad8921d8d24279f44b445ce8be149d6dfdeff9528d4f"),
        &[
            hash(b"ee04c4810f9f9ad71b7f9c8f4d11bb6ad4a587ad2bdce736e30baa0837f2633b"),
            hash(b"4f354e31f4908326c9fb3556d1eeb140aa7ae883a9744a819b7f164a4fe8531c"),
            hash(b"58ca1f06f33535fdb30bd452ec611868d9cedf6032e1282a38dbd28d860f72e1"),
            hash(b"0d9fe1e470b811daf3fe73c547b53d893c45814e1cff922cc08b82a5a32eba71"),
        ],
    ),
    // Temporal Tides before and after the two lion-statue Uses (dc87a3518).
    (
        "oteryn:quest.25_years_of_tibia_quest",
        hash(b"62e672254ec06c84abe3dcff27345a1e760ec4db6d623054e6c6d264ab13fc42"),
        &[hash(
            b"b3c9c00ad772fce24335d2ce5574b2bb7c80721921c575c49657370acf499800",
        )],
    ),
    // q115 train 3 adds the lighthouse route to origin/staging 1ba2acf1cc's ship-deck
    // route; measured with quest_definition_hashes. origin/staging's pin 0f91145ddd22 is
    // the definition before the lighthouse NPC stages and stays admitted with its NPC
    // snapshot defaults, as does b6c4cb0d769 (its s1 stage default comes from the NPC rules).
    (
        "oteryn:quest.authored.a_pirate_s_death_to_me",
        hash(b"e1cc2a31796d57a6d1d4b5baabbff4061ada08f148d300673efbc860849cd035"),
        &[hash(
            b"0e60513c7da6d4871fa3cb3776c8247680d105af5074201593c349e2dbacd15a",
        )],
    ),
    (
        "oteryn:quest.authored.annual_autumn_vintage",
        // q115 train 2 cellar journey merged with origin/staging 9a08f65d7a.
        hash(b"91826ce0374825fc2fa0a210e31fe342ba7bc7489edd745b528518e15228f2fb"),
        &[
            hash(b"1a9ca6c544b24963d11d56f936af1d755b7a095bf07abe7301e462711d5a89bb"),
            // origin/staging 9a08f65d7a.
            hash(b"853f359b487f7ef30722c59503f6fe9bb367793500e29455726a126e55f8fce8"),
        ],
    ),
    (
        "oteryn:quest.authored.bewitched",
        // q115 train 5 adds the spider fang and dry wood ingredient stages.
        BEWITCHED_TRAIN5_PIN,
        &[
            // q115 train 2 cauldron defence merged with the origin/staging 9a08f65d7a
            // favour exchanges (origin/staging 5e34835c38).
            BEWITCHED_BEFORE_INGREDIENTS,
            hash(b"91e2de0e2916705a84f22deaf7d1cd97c44a1dc9b46df674883fe19954532c61"),
            // origin/staging 9a08f65d7a.
            hash(b"2d5676e99d41bea1b5765a44453c37f03928ed7d0bbc535478da0ac2d6a7003e"),
        ],
    ),
    (
        "oteryn:quest.authored.podzilla_quest",
        // q115 train 5 adds Gunther's acceptance to the expedition.
        hash(b"077fdadf3b09ba0d84790f8cf00f1ae152a415f1005c3bb08624a27052ea2331"),
        &[PODZILLA_BEFORE_GUNTHER_ACCEPT],
    ),
    (
        "oteryn:quest.authored.shards_of_a_broken_moon_quest",
        hash(b"aa8ad9380878e4289377109a567f5f4216fbd937feffe77189217724f09772b7"),
        &[
            hash(b"a3afb008a2249c7ddf2e2241cc399103f3733e17a71931d0dab07524006f30bb"),
            hash(b"017c824cbd2082d9c6e569b838d7fd95e3e1110bca61807de40c6ed3421f941f"),
            hash(b"174480a6427e71eb80bf8078f1ff4bc900c65e10068cc5a5ba5938f6be072acf"),
            hash(b"efc05e3c220c5d79f6824505f76c2dad3dffa5894fb7eca021000a4c764bc73a"),
            hash(b"9577ffdd3f3106926a9f10e282a3c327261aebc9c9deced85ec5ef80cd6612c1"),
            hash(b"251591457f8e61fa3865d346cc2731394984b5c96ed10b3da8f89b8deedd3cec"),
            hash(b"8f92193dbdf0c3337315bd43d198ca2e1b54f33263079891e6c1309f11290801"),
            hash(b"f23a1d3e7cc93f2df8ee8d83b3cb530c7fa4ebddf917327e6214a8505f25e558"),
        ],
    ),
    (
        "oteryn:quest.ancient_aucar_outfits_quest",
        hash(b"4221aebf42da88e86fd6cc7d22a06d7f36c8fb1a1483bd0215207dd23aacd556"),
        &[hash(
            b"15af870df9b81d3059e7a8d44bd291d726f5ec7675c62e631252aa7d6d90dfdc",
        )],
    ),
    // q115 train 3's Replica gate entry succeeds the authored premium pin, which
    // GAMEPLAY_PREDECESSORS keeps; these earlier authored pins stay admitted.
    (
        "oteryn:quest.forgotten_knowledge_quest",
        FORGOTTEN_KNOWLEDGE_Q115_TRAIN,
        &[
            hash(b"7c8fb4db0fb8337f76845628b63801630f184e1f98105d1269b39adb9261015f"),
            hash(b"2c3b037dd13d724ea7b0371afc5756318c94d91285bfc6620aa710bb3005899f"),
        ],
    ),
    (
        "oteryn:quest.secret_service_quest",
        // q116 adds the secret-service package openings; the q115 train 5 TBI route stays accepted.
        hash(b"575a570512fd4edb2a746ff70c8571ad3edc2eb733e911684c4867244ccf5712"),
        &[
            hash(b"fe3231c35965f60f0fa11154781261e1bc1fe896a8985f1530ea3fc9563386db"),
            SECRET_SERVICE_BEFORE_TBI,
        ],
    ),
    (
        "oteryn:quest.the_new_frontier_quest",
        NEW_FRONTIER_TRAIN5_PIN,
        &[
            // origin/staging 5e34835c38 pin before the q115 train 5 prison note.
            NEW_FRONTIER_TRAIN2_PIN,
            // origin/staging 9a08f65d7a pins before the q115 train 2 Horizons route.
            hash(b"6aba631a049bcb9213d7192bcc98fcaf7c94ef7ce643c4c741c7f738f3e0a233"),
            hash(b"6b29866c0cd2a9c1077702297d625de133557bdff9f6d056ec88a75324aa9906"),
            hash(b"e781a83be954e7111b4aec158c5d0f17e101441b1c242380cd8d432f55d019ef"),
            hash(b"f419510de4813df96a8270dcd2f648101981daa98ef1fe46fade5dab4d636984"),
            hash(b"78161561d1fda5955ac5783020a521447d1924558bd69fad889b1bf8ba39a4d6"),
            hash(b"af6dcf481c46b3e06577bd6ba47cb37fa06aca9e37b48b21c36b6159b3b4d462"),
            hash(b"cb5d7d7008e10821fc65677dec2475d278235b7f5c82ac1f99a2e615873b9e1c"),
            // Before the Mission 8 Ztiss and Mission 10 Chrak and Ongulf writers.
            NEW_FRONTIER_PRE_ARENA_PIN,
            NEW_FRONTIER_PRE_HORIZONS_PIN,
            // Staging's arena sequence before the Mission 8 and 10 writers merged in.
            hash(b"681e73c68604d4488d59e5b6007e1db4aa297a234a7820b9b1d6bbe79f517407"),
        ],
    ),
    // Preserve Threatened Dreams saves from before the Swan Feather Cloak trade.
    (
        "oteryn:quest.threatened_dreams_quest",
        hash(b"76158cbe5243c93cfad4168c3760527c5936f294848e3583af1f74e27a2598ad"),
        &[
            hash(b"a0a6f7fd39f20e35036eb9c202674b86e286ac5d87dc1fb00641cad25b8df0e4"),
            hash(b"478a0f2b0931b6cbe833639175463833379228326e07cabb52ef521fdaf6f356"),
            hash(b"336c2775a763ae75629ef88a71507507c49cae97e4d0187230f8b0f5c827935a"),
            hash(b"17e20baa75f9e647e62fa2182e8daed4eed2377ddee554651493e0d5be6df40a"),
            hash(b"a806becff3e5c37fbe977b4b56e2cd23c0f80fc34f91a3f25aec5f519c66971c"),
            hash(b"35612757baaef03c4aff76cead8a8b4a1523a5f958f715bcf275aca8662b02d9"),
            hash(b"f7cb4cd099cf8375db64f7a1b09c540c9af27edd7d8224563bca97f6c76f7c2d"),
            hash(b"6b607c13c25624eca1a845f79957af6f0dbb916a99c78048ed4b6a7f9b52089e"),
            hash(b"32d7ffe9008340c7fe3638089a1f0186da829aa9aff67084e7b15840b4fb6752"),
            hash(b"270725e5daef3e43c211fc7f6061db2d4af2ccc1ed924bc942bf76240497e96a"),
        ],
    ),
    (
        "oteryn:quest.within_the_tides_quest",
        hash(b"657b8e8dbd31ff178af68ace8f069f6999de3dc3210658332a937e990f9a78a7"),
        &[
            hash(b"9e38d1d1bc32f5814b054dead83c97d2d19f9c1b2311cc58c023ea2527104fda"),
            hash(b"800e9e4d82e51a3ad714100d0ee2da070d0ccc602a8f11192a328b7c15ee7f90"),
            hash(b"a6b494de0c85fbfe39c3c3b6f7518673ce8a19714ac72fd770e797dc181aa28d"),
            hash(b"2e833dd50075afb13127cc96fd75d66207aa05826a371b0aebd61080e381f42e"),
            hash(b"8c975a1e11f5848369cc150aaac3d56c06841e2e97a1ad283af4dd3afe00d6f3"),
            hash(b"83a3f490f7e4ee2ee9afe7a3014896a6e78dad249185cbc66cfdf82e08d91c99"),
            hash(b"f6963bf765edc9b07529feb17953db9550edaed5016e5147c1ad149d8590f0a8"),
            hash(b"1cc07b2d2fcb9c3f1a67a58adab38f4a0f204867393fae99856272e286a7ed09"),
            hash(b"6f7c47def86e30909140a92a75bd59d76bee484539381c04e503b04c666d6dff"),
            hash(b"639417cc001c96dece15b0ffa9566805cc8d38f1d12e85ba3a239e67f48e07e5"),
        ],
    ),
];

pub(super) fn published_hash(quest: &str, current: DefinitionHash) -> DefinitionHash {
    CITATION_REFRESHES
        .iter()
        .find(|(owner, refreshed, _)| *owner == quest && refreshed.contains(&current))
        .map_or(current, |(_, _, published)| *published)
}

const TIBIA_TALES: &str = "oteryn:quest.tibia_tales";

/// Reconstruct the published Tibia Tales definition by removing only q115's
/// additive tracks and callbacks (hidden threats and the Lions Rock fountain).
/// Accept it only if it matches a known pin: Lions Rock, or the Arito entrance
/// pin it became in the composed q115 train.
fn before_hidden_threats(catalogue: &QuestStateCatalogue) -> Option<DefinitionHash> {
    catalogue.transition("oteryn:quest-callback/hidden-threats/heat-first")?;
    let tracks: Vec<_> = catalogue
        .tracks
        .values()
        .filter(|track| track.quest == TIBIA_TALES)
        .cloned()
        .collect();
    let transitions: Vec<_> = catalogue
        .transitions
        .values()
        .filter(|transition| transition.quest == TIBIA_TALES)
        .cloned()
        .collect();
    let rebuilt = QuestStateCatalogue::new(
        catalogue.content_revision(),
        tracks.clone(),
        transitions.clone(),
    )
    .ok()?;
    if rebuilt.definition_hash(TIBIA_TALES) != catalogue.definition_hash(TIBIA_TALES) {
        return None;
    }
    let previous = QuestStateCatalogue::new(
        catalogue.content_revision(),
        tracks
            .into_iter()
            .filter(|track| !is_tibia_tales_addition_track(&track.key))
            .collect(),
        transitions
            .into_iter()
            .filter(|transition| !is_tibia_tales_addition_transition(&transition.key))
            .collect(),
    )
    .ok()?
    .definition_hash(TIBIA_TALES)?;
    (previous == TIBIA_TALES_WITH_LIONS_ROCK || previous == TIBIA_TALES_WITH_ARITO_ENTRANCE)
        .then_some(previous)
}

/// A Tibia Tales track added by the hidden-threats unit or the Lions Rock fountain.
/// Every predecessor reconstruction strips both addition sets.
fn is_tibia_tales_addition_track(key: &str) -> bool {
    key == super::lions_rock::FOUNTAIN_CLOCK
        || key
            .strip_prefix("oteryn:quest-progress/quest/u11_50/hidden_threats/")
            .is_some_and(|suffix| {
                matches!(
                    suffix,
                    "forge_uses"
                        | "corym_works_door01"
                        | "corym_works_door02"
                        | "corym_works_door03"
                )
            })
}

/// A Tibia Tales callback added by the hidden-threats unit or the Lions Rock fountain.
fn is_tibia_tales_addition_transition(key: &str) -> bool {
    super::lions_rock::FOUNTAIN_TRANSITIONS.contains(&key)
        || key.starts_with("oteryn:quest-callback/hidden-threats/")
}

// The exact replacement NPC snapshots have the same absent-track defaults as the
// earlier live snapshots. Preserve both under the measured active definition.
const NPC_SNAPSHOT_PREDECESSORS: &[(&str, DefinitionHash, DefinitionHash, DefinitionHash)] = &[
    (
        "oteryn:quest.grave_danger_quest",
        hash(b"d1cdf6655a94744e239e485b9051f8e7d073be20d228a64e2fd1e19eda40840a"),
        GRAVE_DANGER_PRE_ZELOS,
        hash(b"62b1a9c525aea095845afd89a9bfa0d478b729b851dc86d006eacb3b5b405e2f"),
    ),
    (
        "oteryn:quest.hero_of_rathleton_quest",
        HERO_OF_RATHLETON_SHARED_TRIALS,
        HERO_OF_RATHLETON_PRE_NPC,
        hash(b"aec1fbb66d6cbb19a6d3d9fa5c3a51999d1f159c8d1cee8d427ad3075adea0a5"),
    ),
    // The q115 train 3 NPC snapshot (quest_definition_hashes --npc-predecessor on train 3
    // merged with origin/staging 9a08f65d7a) replaces both Lion's Rock snapshots.
    // The q115 Spider Cult and Jack NPC snapshot replaces both Lion's Rock snapshots;
    // it is unchanged under Arito's task (q115 train 2).
    (
        "oteryn:quest.tibia_tales",
        TIBIA_TALES_WITH_ARITO_ENTRANCE,
        hash(b"26e770c01a6deddd293cde040494caabee10def864f616bac7e8afa01b7d5dde"),
        hash(b"634a24dcd885224f9b05daebd0dcb64fa6f3c2b85007568345d604adb97970f6"),
    ),
    (
        "oteryn:quest.tibia_tales",
        TIBIA_TALES_WITH_ARITO_ENTRANCE,
        hash(b"52cc0637ab01ee36326fbbd0f9f89aa45579e78d280cfea01ca44481eb27d64c"),
        hash(b"634a24dcd885224f9b05daebd0dcb64fa6f3c2b85007568345d604adb97970f6"),
    ),
];

fn retain_npc_snapshot_predecessors(catalogue: &mut QuestStateCatalogue) {
    let tibia_tales_prior = before_hidden_threats(catalogue);
    for &(quest, active, saved, replacement) in NPC_SNAPSHOT_PREDECESSORS {
        if active_before_fountain(catalogue, quest) != Some(active)
            && !(quest == TIBIA_TALES && tibia_tales_prior == Some(active))
        {
            continue;
        }
        let defaults = match quest {
            "oteryn:quest.grave_danger_quest" => catalogue
                .declared_tracks()
                .filter(|track| track.quest == quest)
                .map(|track| (track.key.clone(), track.initial))
                .collect(),
            "oteryn:quest.hero_of_rathleton_quest" => {
                let Some(defaults) = super::npc_rules::legacy_definition_hash(catalogue, quest)
                    .and_then(|latest| {
                        super::npc_rules::legacy_defaults(catalogue, quest, &latest)
                    })
                else {
                    continue;
                };
                defaults.clone()
            }
            // The NPC pin now also covers the Lions Rock fountain clock; the
            // replacement snapshot predates it.
            super::lions_rock::QUEST
                if super::npc_rules::legacy_defaults(catalogue, quest, &replacement).is_none() =>
            {
                let Some(defaults) = super::npc_rules::legacy_definition_hash(catalogue, quest)
                    .and_then(|latest| {
                        super::npc_rules::legacy_defaults(catalogue, quest, &latest)
                    })
                else {
                    continue;
                };
                let mut defaults = defaults.clone();
                defaults.remove(super::lions_rock::FOUNTAIN_CLOCK);
                defaults
            }
            _ => {
                let Some(defaults) =
                    super::npc_rules::legacy_defaults(catalogue, quest, &replacement)
                else {
                    continue;
                };
                defaults.clone()
            }
        };
        let predecessors = catalogue.predecessors.entry(quest.into()).or_default();
        for pin in [saved, replacement] {
            if let Some(previous) = predecessors.iter_mut().find(|entry| entry.hash == pin) {
                previous.defaults.clone_from(&defaults);
            } else {
                predecessors.push(NpcDefinitionPredecessor {
                    hash: pin,
                    defaults: defaults.clone(),
                });
            }
        }
    }
}

/// Keep the published plan markers when this package refreshes a shard or
/// placement index citation. The live documents retain their exact citations.
pub(super) fn preserve_plan_citations(sources: &mut [String]) {
    const REFRESHES: &[(&str, &str, &str)] = &[
        (
            "canonical:content/quests/definitions/quests-00000-00099.json:1#",
            "fa447fc76c3dcb81f9b7da83bfaa926588a132c79d603dcc8500786053a4e6f6",
            "aa7c8f0615324ce8dbbdbeba70f8452bd008b3ea67758ca859a3ee5627d43dbd",
        ),
        (
            "canonical:content/quests/definitions/quests-00100-00199.json:1#",
            "3aa8003127f2d71f3cf81429aea9e4e970a6e9cb631240e98490cbf3b7673b53",
            "e798c93b28212c0c26dcb2b588c7b09f949617947cb44ffd6ac5ad9271257d08",
        ),
        (
            "canonical:content/quests/definitions/quests-00200-00299.json:1#",
            "82a0071497344a02ea912d4b8be220557fdd1b7aeb4292dfb76eb88246117ab9",
            "93396f2035c3efe01e973db299172b86f00ec18359917f34ae0043abba3ff610",
        ),
        (
            "content/world/placements/index.json:1:",
            "7ea2556fd4cb665aa606b8655ea90128a10011b219a499b6e0ee44424f5e06d6",
            "42215599a78bde380c790ee79b9369756d0af55a7226a40ad2535c4974f877bd",
        ),
    ];
    for source in sources {
        let Some((citation, digest)) = source.rsplit_once(":sha256:") else {
            continue;
        };
        if let Some(&(_, _, published)) = REFRESHES
            .iter()
            .find(|&&(prefix, refreshed, _)| source.starts_with(prefix) && digest == refreshed)
        {
            source.replace_range(citation.len() + ":sha256:".len().., published);
        }
    }
}

pub(super) fn retain_predecessors(catalogue: &mut QuestStateCatalogue) {
    let prior = before_hidden_threats(catalogue);
    retain(
        catalogue,
        GAMEPLAY_PREDECESSORS
            .iter()
            .chain([&NEW_FRONTIER_NATIVE_PREDECESSORS]),
        prior,
    );
    if let Some(hash) = prior {
        let predecessors = catalogue
            .predecessors
            .entry(TIBIA_TALES.into())
            .or_default();
        if !predecessors
            .iter()
            .any(|predecessor| predecessor.hash == hash)
        {
            predecessors.push(NpcDefinitionPredecessor {
                hash,
                defaults: Default::default(),
            });
        }
    }
    retain_npc_snapshot_predecessors(catalogue);
    retain_troll_sabotage_pre_npc_defaults(catalogue);
}

// Troll Sabotage world callbacks extend the definition before its NPC programme is
// lowered, so the published pre-NPC save keeps that programme's absent-track defaults.
fn retain_troll_sabotage_pre_npc_defaults(catalogue: &mut QuestStateCatalogue) {
    const QUEST: &str = "oteryn:quest.troll_sabotage_quest";
    let Some((_, defaults)) = catalogue.npc_legacy.get(QUEST).cloned() else {
        return;
    };
    if let Some(entry) = catalogue.predecessors.get_mut(QUEST).and_then(|entries| {
        entries
            .iter_mut()
            .find(|entry| entry.hash == TROLL_SABOTAGE_PRE_NPC)
    }) {
        entry.defaults = defaults;
    }
}

pub(super) fn retain_authored_predecessors(catalogue: &mut QuestStateCatalogue) {
    retain(catalogue, AUTHORED_GAMEPLAY_PREDECESSORS, None);
}

/// These bindings only add tracks and transitions. Preserve the definition of
/// each quest before those additions so characters already on the route can continue.
pub(super) fn retain_quest_slice_predecessors(catalogue: &mut QuestStateCatalogue) {
    const ADDITIONS: &[(&str, &[&str], &[&str])] = &[
        (
            "oteryn:quest.between_the_lines_quest",
            &["oteryn:quest-progress/quest/between_the_lines/inkwing"],
            &["oteryn:quest-transition/between-the-lines/inkwing-defeat"],
        ),
        (
            "oteryn:quest.bloody_tusks_quest",
            &[],
            &["oteryn:quest-reward/bloody-tusks-into-the-grave"],
        ),
        (
            "oteryn:quest.feral_trappers_quest",
            &["oteryn:quest-progress/m01c-feral-trappers-crocodiles"],
            &["oteryn:quest-transition/native-kills/m01c-feral-trappers-crocodile"],
        ),
        (
            "oteryn:quest.the_dream_courts_quest",
            &[],
            &[
                "oteryn:quest-reward/dream-courts-join-summer",
                "oteryn:quest-reward/dream-courts-report-ward-stones",
                "oteryn:quest-transition/dream-courts/nightmare-beast-defeat",
            ],
        ),
        (
            "oteryn:quest.the_ice_islands_quest",
            &["oteryn:quest-progress/quest/u8_0/the_ice_islands/memory_crystal"],
            &[
                "oteryn:quest-reward/waterskin-of-mead-memory-crystal-report",
                "oteryn:quest-reward/waterskin-of-mead-mine-handoff",
            ],
        ),
    ];
    for &(quest, added_tracks, added_transitions) in ADDITIONS {
        if !added_transitions
            .iter()
            .all(|key| catalogue.transition(key).is_some())
        {
            continue;
        }
        let tracks = catalogue
            .tracks
            .iter()
            .filter(|(key, track)| track.quest == quest && !added_tracks.contains(&key.as_str()))
            .map(|(key, track)| (key.clone(), track.clone()))
            .collect();
        let transitions = catalogue
            .transitions
            .iter()
            .filter(|(key, transition)| {
                transition.quest == quest && !added_transitions.contains(&key.as_str())
            })
            .map(|(key, transition)| (key.clone(), transition.clone()))
            .collect();
        let hash = published_hash(quest, super::definition_hash(quest, &tracks, &transitions));
        catalogue
            .predecessors
            .entry(quest.into())
            .or_default()
            .push(NpcDefinitionPredecessor {
                hash,
                defaults: tracks
                    .into_values()
                    .map(|track| (track.key, track.initial))
                    .collect(),
            });
    }
}

// Strip only the Firewalker journey additions when reconstructing railway-era saves.
fn beregar_before_journey(catalogue: &QuestStateCatalogue, before_railway: bool) -> DefinitionHash {
    const QUEST: &str = "oteryn:quest.the_hidden_city_of_beregar_quest";
    let tracks = catalogue
        .tracks
        .iter()
        .filter(|(key, track)| {
            track.quest == QUEST
                && !matches!(
                    key.rsplit('/').next(),
                    Some(
                        "pythius_defeated"
                            | "pythius_dungeon"
                            | "pythius_fight"
                            | "pythius_portal_open"
                    )
                )
        })
        .map(|(key, track)| (key.clone(), track.clone()))
        .collect();
    let transitions = catalogue
        .transitions
        .iter()
        .filter(|(key, transition)| {
            transition.quest == QUEST
                && !key.starts_with("oteryn:quest-callback/beregar/")
                && key.as_str() != "oteryn:quest-transition/native-kills/beregar/pythius"
                && !(before_railway
                    && key.starts_with("oteryn:quest-callback/batch3/the_hidden_city_of_beregar/"))
        })
        .map(|(key, transition)| (key.clone(), transition.clone()))
        .collect();
    super::definition_hash(QUEST, &tracks, &transitions)
}

#[cfg(test)]
pub(super) fn beregar_before_railway(catalogue: &QuestStateCatalogue) -> DefinitionHash {
    beregar_before_journey(catalogue, true)
}

fn retain<'a>(
    catalogue: &mut QuestStateCatalogue,
    pins: impl IntoIterator<Item = &'a GameplayPredecessors>,
    tibia_tales_prior: Option<DefinitionHash>,
) {
    let before_fountain = tibia_tales_before_fountain(catalogue);
    if let Some(hash) = before_fountain {
        let predecessors = catalogue
            .predecessors
            .entry(super::lions_rock::QUEST.into())
            .or_default();
        if !predecessors.iter().any(|entry| entry.hash == hash) {
            predecessors.push(NpcDefinitionPredecessor {
                hash,
                defaults: Default::default(),
            });
        }
    }
    for &(quest, current, previous) in pins {
        let active = catalogue.definition_hash(quest);
        let active = if quest == super::lions_rock::QUEST {
            before_fountain.or(active)
        } else {
            active
        };
        let beregar_extension = quest == "oteryn:quest.the_hidden_city_of_beregar_quest"
            && catalogue
                .transition("oteryn:quest-transition/native-kills/beregar/pythius")
                .is_some()
            && beregar_before_journey(catalogue, false) == current;
        if is_successor(quest, current, active)
            || beregar_extension
            || (quest == TIBIA_TALES
                && tibia_tales_prior.is_some_and(|prior| is_successor(quest, current, Some(prior))))
        {
            let unit_pin = (beregar_extension
                || is_content_train_successor(quest, current, active))
            .then_some(current);
            // A save written on an earlier train successor of the same unit pin
            // (the staging definition before this train) stays accepted.
            let earlier_trains = CONTENT_TRAIN_SUCCESSORS
                .iter()
                .filter(|&&(owner, unit, train)| {
                    unit_pin.is_some() && owner == quest && unit == current && active != Some(train)
                })
                .map(|&(_, _, train)| train);
            let predecessors = catalogue.predecessors.entry(quest.into()).or_default();
            for hash in previous
                .iter()
                .copied()
                .chain(unit_pin)
                .chain(earlier_trains)
            {
                if !predecessors
                    .iter()
                    .any(|predecessor| predecessor.hash == hash)
                {
                    predecessors.push(NpcDefinitionPredecessor {
                        hash,
                        defaults: Default::default(),
                    });
                }
            }
        }
    }
}

pub(super) fn retain_hunt_and_wrath_predecessors(catalogue: &mut QuestStateCatalogue) {
    // Captured with quest_definition_hashes on the merge base, origin/main,
    // the reviewed branch tips, and the current catalogue. Existing defaults are unchanged.
    const PINS: &[GameplayPredecessors] = &[
        (
            "oteryn:quest.killing_in_the_name_of_quest",
            REGIONAL_HUNT_PIN,
            &[
                hash(b"70acf81ba8173e19f9932c9b932d80bf41cf6c2f13e63d5587b9dc4a1f96e051"),
                hash(b"92bf087bc5d571e39874da82ba7e1b8d24d60fdebc569d16420fb5b947b057c0"),
                hash(b"4a317ee678707134f01b13b2bd781e299c7d781df6bb6efb644259f7b62085d3"),
                hash(b"dbb0bbd7ead5a280f2085e685637ff0071e3c04013fb937376d89901950e6e61"),
                hash(b"eec799aef21078c75e2e7ffaabab6e71f8c59f9310d376854f9bbe9ab57ddab5"),
                hash(b"a7f389a365008c76a903abdf77166d015d73d5824067df9b08a83d89d00d06c2"),
                hash(b"c52fbe6ca8b4f44b34216ac7f1b1220cf101d4af00d8991fa45cabe4847a3294"),
                hash(b"0fd0c8c8cc7691bd22cb31db5f67fbdff23d2a452ce2388e08e019739b789f27"),
            ],
        ),
        (
            "oteryn:quest.wrath_of_the_emperor_quest",
            WRATH_PIN,
            &[
                hash(b"7c993a123fbb6efa4726cc53c5637c2c39fdc5f0ca1108b0ae29462b166922d7"),
                hash(b"4008c942f4be671e371d178b248ccb8b4c2e4b1abc21a8792d321843074d31dc"),
                hash(b"1b0477703b4e5b6a3b0d31fbbc06f4c3f466db6f41cbca8d10d5935408eb0ea8"),
                hash(b"43fbc448d162ab6f6801c1de3b566669a10d2bee97b27b1fc10058a9ff7d99cd"),
                hash(b"542b939eb16b9ce3692470efa448e7a90e5dfc3e409061960aa894cb90fd3ba6"),
                hash(b"2956758279011af614d2ef72d62625dfa7532a8788fdc04ac9d9bbbf46c48e86"),
                hash(b"58e9e5d6281350894a50b1903b1bce8e3bcc0c8f67d20407f7ef73ae8313a7cf"),
                // Origin/staging 4acfc377b before Payback Time.
                hash(b"35444919ad3980650d3f18523963a8e843a7fbbd89d993cf8071a95303a3f177"),
                // Origin/staging 831da7fde1, before the Zalamon opening dropped its Premium gate.
                WRATH_BEFORE_ZALAMON_PREMIUM,
            ],
        ),
        (
            "oteryn:quest.hunting_for_tokens",
            hash(b"2deb412a6f973a5c88e2915f18ca00b092cefb50ca825ac4fc3169759e19ef21"),
            &[
                hash(b"697aa47c5147077c4931644597aefe3ef96698212b6e1f4c84143d90d32a9592"),
                hash(b"0ef835e4fe57b7f3483e2e3f5b7c88086e5b83e94f09ddbdcd1c276f9155ca83"),
            ],
        ),
        (
            "oteryn:quest.present_quest",
            hash(b"50822b5d22b5c9763a4892271213c5f15a332bd9bf56d30ee5e8e750dd5dbd11"),
            &[hash(
                b"5d491ab6c563697f5d5318b0b9c3464878c505c7cb10c7a9f116cc712bddc859",
            )],
        ),
        (
            "oteryn:quest.vampire_hunter_quest",
            hash(b"8296a12d921ee5e0c5a64636fd14690104160faafa8e0e10f09d6975fac6c7a0"),
            &[hash(
                b"1c364b5af97b6e6a9bea86be0e9bed30a8778c234e49af4bf81d23977950931e",
            )],
        ),
    ];
    retain(catalogue, PINS, None);
    retain(catalogue, TOKEN_EXCHANGE_PREDECESSORS, None);
}

// Generated with quest_definition_hashes on main and the reviewed exchange catalogue.
const TOKEN_EXCHANGE_PREDECESSORS: &[GameplayPredecessors] = &[(
    "oteryn:quest.rift_warrior_outfits_quest",
    hash(b"59e73314648b213f65869a0b306e35bbe1ad4985c357faec5f79dbdb56155293"),
    &[
        hash(b"2bea7fe1165bfca2838ecf0913dee9dbbe253b05e001f367ae19944a020abc49"),
        hash(b"c78651384e378afe5e740ecccbbd20354a80c4baf1abf6190fae1d21247c1a94"),
    ],
)];

pub(super) fn retain_daily_predecessors(catalogue: &mut QuestStateCatalogue) {
    retain(catalogue, DAILY_PREDECESSORS, None);

    // Preserve each pre-NPC catalogue's absent-track values. The listed tracks
    // first appeared after the saved definition (origin/main, e2750951 or 6ed77c6).
    for (quest, active, current_npc, previous, added_tracks) in [
        (
            BIGFOOT,
            BIGFOOT_DAILY_PIN,
            hash(b"5b0174c4ef48cb8a07af8b714a8147f12a34c1cad004617791b3ce66f2f25d24"),
            hash(b"f4aea058bd9f28e4c1f12b44413cc4f37ad6ad8488246bc66626f8d7b497ddc8"),
            &[BIGFOOT_CRYSTAL_PACKAGES][..],
        ),
        (
            BIGFOOT,
            BIGFOOT_DAILY_PIN,
            hash(b"5b0174c4ef48cb8a07af8b714a8147f12a34c1cad004617791b3ce66f2f25d24"),
            hash(b"dfe6bb5c8b930d54b72eec6ac8092638ec142437e0e9277984770e617641bf6e"),
            &[],
        ),
        (
            "oteryn:quest.killing_in_the_name_of_quest",
            REGIONAL_HUNT_PIN,
            REGIONAL_HUNT_NPC_PIN,
            hash(b"0e8dbe9c22d927f578ce13cc34422aca2ba6c26d115e16ec5f4efc0559858e3e"),
            &[],
        ),
        (
            DANGEROUS_DEPTHS,
            DANGEROUS_DEPTHS_DAILY_PIN,
            hash(b"e5858e053f87e18aff3b8719ad1e6631264aa546ce702be8a27dd36e9ec9c8ea"),
            hash(b"b40749d3d6b71955c959b55b17a6041183beb23d80ac97e6ce96a5997ea25722"),
            &[],
        ),
        (
            "oteryn:quest.killing_in_the_name_of_quest",
            REGIONAL_HUNT_PIN,
            REGIONAL_HUNT_NPC_PIN,
            hash(b"a93a877941b43d3bd8af8164f1703f9be75d069267f9d507f016097a869494a8"),
            &[
                "oteryn:quest-progress/hunting-tasks/blue-djinns/phase",
                "oteryn:quest-progress/hunting-tasks/green-djinns/phase",
                "oteryn:quest-progress/hunting-tasks/minotaurs/phase",
                "oteryn:quest-progress/hunting-tasks/necromancers/phase",
                "oteryn:quest-progress/hunting-tasks/pirates/boss-visits",
                "oteryn:quest-progress/hunting-tasks/pirates/phase",
            ],
        ),
        (
            "oteryn:quest.killing_in_the_name_of_quest",
            REGIONAL_HUNT_PIN,
            REGIONAL_HUNT_NPC_PIN,
            hash(b"3ab25e379c74158e9a2f9a093fd6684084de2e257e6d179ac39f426268768ff1"),
            &[
                "oteryn:quest-progress/chosen/killing_in_the_name_of/count",
                "oteryn:quest-progress/chosen/killing_in_the_name_of/phase",
                "oteryn:quest-progress/chosen/killing_in_the_name_of/reported",
                "oteryn:quest-progress/hunting-tasks/blue-djinns/phase",
                "oteryn:quest-progress/hunting-tasks/green-djinns/phase",
                "oteryn:quest-progress/hunting-tasks/minotaurs/phase",
                "oteryn:quest-progress/hunting-tasks/necromancers/phase",
                "oteryn:quest-progress/hunting-tasks/pirates/boss-visits",
                "oteryn:quest-progress/hunting-tasks/pirates/phase",
            ],
        ),
        (
            "oteryn:quest.wrath_of_the_emperor_quest",
            WRATH_PIN,
            WRATH_NPC_PIN,
            hash(b"f3d60b1ad2225008433ceaea7e987126f6303e627da3a332c4ef54d4dedd3adb"),
            &[
                "oteryn:quest-progress/wrath-city/completed",
                "oteryn:quest-progress/wrath-city/crate-collected-at",
                "oteryn:quest-progress/wrath-city/fish-collected-at",
                "oteryn:quest-progress/wrath-city/last-report",
            ],
        ),
        (
            "oteryn:quest.wrath_of_the_emperor_quest",
            WRATH_PIN,
            WRATH_NPC_PIN,
            hash(b"6eaae3ce74eaedd8e8bd32d9714a148691090c7db9ba5be350f4f7bf6584c7b6"),
            &[
                "oteryn:quest-progress/1150",
                "oteryn:quest-progress/chosen/wrath/crystals",
                "oteryn:quest-progress/chosen/wrath/magistrati",
                "oteryn:quest-progress/chosen/wrath/nobles",
                "oteryn:quest-progress/chosen/wrath/stage",
                "oteryn:quest-progress/wrath-city/completed",
                "oteryn:quest-progress/wrath-city/crate",
                "oteryn:quest-progress/wrath-city/crate-collected-at",
                "oteryn:quest-progress/wrath-city/fish",
                "oteryn:quest-progress/wrath-city/fish-collected-at",
                "oteryn:quest-progress/wrath-city/last-report",
                "oteryn:quest-progress/wrath-city/prisoners",
                "oteryn:quest-progress/wrath-city/supplies",
            ],
        ),
    ] {
        if catalogue.definition_hash(quest) != Some(active) {
            continue;
        }
        let Some((_, source_defaults)) = catalogue
            .npc_legacy
            .get(quest)
            .filter(|(pin, _)| *pin == current_npc)
        else {
            continue;
        };
        let predecessors = catalogue.predecessors.entry(quest.into()).or_default();
        if predecessors.iter().all(|entry| entry.hash != previous) {
            let mut defaults = source_defaults.clone();
            for &track in added_tracks {
                defaults.remove(track);
            }
            predecessors.push(NpcDefinitionPredecessor {
                hash: previous,
                defaults,
            });
        }
    }
}

/// The active hash, with Tibia Tales judged by its definition before the fountain clock.
fn active_before_fountain(catalogue: &QuestStateCatalogue, quest: &str) -> Option<DefinitionHash> {
    let active = catalogue.definition_hash(quest);
    if quest == super::lions_rock::QUEST {
        tibia_tales_before_fountain(catalogue).or(active)
    } else {
        active
    }
}

/// Only the two admitted source transitions and their new clock were added; the
/// hidden-threats additions are stripped as well.
fn tibia_tales_before_fountain(catalogue: &QuestStateCatalogue) -> Option<DefinitionHash> {
    use super::lions_rock::{FOUNTAIN_CLOCK, FOUNTAIN_TRANSITIONS, QUEST};
    catalogue.track(FOUNTAIN_CLOCK)?;
    if FOUNTAIN_TRANSITIONS
        .iter()
        .any(|key| catalogue.transition(key).is_none())
        || catalogue.hashes.get(QUEST).copied()
            != Some(super::definition_hash(
                QUEST,
                &catalogue.tracks,
                &catalogue.transitions,
            ))
    {
        return None;
    }
    let tracks = catalogue
        .tracks
        .iter()
        .filter(|(key, track)| track.quest == QUEST && !is_tibia_tales_addition_track(key))
        .map(|(key, track)| (key.clone(), track.clone()))
        .collect();
    let transitions = catalogue
        .transitions
        .iter()
        .filter(|(key, transition)| {
            transition.quest == QUEST && !is_tibia_tales_addition_transition(key)
        })
        .map(|(key, transition)| (key.clone(), transition.clone()))
        .collect();
    let previous = super::definition_hash(QUEST, &tracks, &transitions);
    Some(published_hash(QUEST, previous))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quest::{loader, npc_rules};

    const ASURA_PALACE: &str = "oteryn:quest.authored.asura_palace_quest";
    // The three-chamber Asura Palace pin; captured from the reviewed package loader.
    const ASURA_THREE_CHAMBER_PIN: DefinitionHash =
        hash(b"7d2ff46451588dd3ff2352c5db743480e1511730cce8c4ffcdf10f716a1d7caa");

    fn asura_three_chamber_defaults() -> Result<std::collections::BTreeMap<String, i64>, String> {
        let snapshot: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../content/quests/authoring/asura-palace-predecessor.json"
        ))
        .map_err(|error| error.to_string())?;
        let quest = &snapshot["quests"][0];
        assert_eq!(quest["quest"], ASURA_PALACE);
        quest["tracks"]
            .as_array()
            .ok_or("Asura snapshot tracks")?
            .iter()
            .map(|track| {
                Ok((
                    track["key"].as_str().ok_or("track key")?.to_owned(),
                    track["initial"].as_i64().ok_or("track initial")?,
                ))
            })
            .collect()
    }

    #[test]
    fn plan_citations_normalize_only_the_known_digest_and_source() {
        let known = "canonical:content/quests/definitions/quests-00000-00099.json:1#quest:sha256:";
        let other = "canonical:content/quests/definitions/quests-00300-00351.json:1#quest:sha256:";
        let refreshed = "fa447fc76c3dcb81f9b7da83bfaa926588a132c79d603dcc8500786053a4e6f6";
        let published = "aa7c8f0615324ce8dbbdbeba70f8452bd008b3ea67758ca859a3ee5627d43dbd";
        let mut citations = [
            format!("{known}{refreshed}"),
            format!("{known}{published}"),
            format!("{other}{refreshed}"),
        ];
        preserve_plan_citations(&mut citations);
        assert_eq!(
            citations,
            [
                format!("{known}{published}"),
                format!("{known}{published}"),
                format!("{other}{refreshed}"),
            ]
        );
    }

    #[test]
    fn iceberg_raid_journey_allows_the_staging_survey_save() -> Result<(), String> {
        let state =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let (quest, current, previous) = CHAKOYA_ICEBERG_PREDECESSORS;
        assert_eq!(state.catalogue().definition_hash(quest), Some(current));
        assert!(npc_rules::legacy_defaults(state.catalogue(), quest, &previous[0]).is_some());
        Ok(())
    }

    // Every quest whose definition q115 train 5 changes, with its origin/staging
    // 5e34835c38 pin. An unfinished save on that pin must stay writable.
    #[test]
    fn q115_train5_keeps_every_staging_save_it_changes() -> Result<(), String> {
        let state =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let catalogue = state.catalogue();
        for (quest, staging) in [
            (
                "oteryn:quest.authored.bewitched",
                BEWITCHED_BEFORE_INGREDIENTS,
            ),
            (
                "oteryn:quest.authored.podzilla_quest",
                PODZILLA_BEFORE_GUNTHER_ACCEPT,
            ),
            (
                "oteryn:quest.berserk_potion_quest",
                hash(b"bd1eefb96d02b79b52d3e9f22fa278af0e2c4500afb77d7c8e0ce4034d3374c3"),
            ),
            (
                "oteryn:quest.frost_dragon_quest",
                hash(b"32f4c651d38548cbe54d517d49687d552c6c603426937fb1b116c0cad069f179"),
            ),
            (
                "oteryn:quest.fury_gates_mini_world_change",
                FURY_GATES_BEFORE_SEAL_ACTION,
            ),
            (
                "oteryn:quest.secret_service_quest",
                SECRET_SERVICE_BEFORE_TBI,
            ),
            (
                "oteryn:quest.the_new_frontier_quest",
                NEW_FRONTIER_TRAIN2_PIN,
            ),
        ] {
            assert_ne!(catalogue.definition_hash(quest), Some(staging), "{quest}");
            assert!(
                npc_rules::legacy_defaults(catalogue, quest, &staging).is_some(),
                "{quest} refuses its staging save"
            );
        }
        Ok(())
    }

    // Every quest whose definition q115 train 6 changes, with its pin on staging
    // 8c78f7e402 before train 6 (measured with quest_definition_hashes). An unfinished
    // save on that pin must stay writable.
    #[test]
    fn q115_train6_keeps_every_staging_save_it_changes() -> Result<(), String> {
        let state =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let catalogue = state.catalogue();
        for (quest, staging) in [
            (
                "oteryn:quest.berserker_treasure_quest",
                hash(b"1b148e12e46b0b5bfb01302b4ef4a73bfe2631efe8f2ffa94ac054a5cf1b8e43"),
            ),
            (
                "oteryn:quest.black_knight_quest",
                hash(b"41c65cd335036b76c2f350b0bd8cc0c2be8a58caf939fa71f07da1c482c9aba7"),
            ),
            (
                "oteryn:quest.fire_feathered_native",
                hash(b"2f35e50eaed05b1c97321116b1127110be0b1ac4417f644d215f042475f8bdd2"),
            ),
            (
                "oteryn:quest.makeshift_warrior_outfits_quest",
                hash(b"28b40fdb11cb356d5ff6eb2cbaa002c8e2e5297e4a612154699e1777a7be4725"),
            ),
            (
                "oteryn:quest.what_a_foolish_quest",
                hash(b"aac6f37be0dff0e8d60321d043d09fc82b3553b76ba6eaee94aff096f3649850"),
            ),
        ] {
            assert_ne!(catalogue.definition_hash(quest), Some(staging), "{quest}");
            assert!(
                npc_rules::legacy_defaults(catalogue, quest, &staging).is_some(),
                "{quest} refuses its staging save"
            );
        }
        Ok(())
    }

    #[test]
    fn review_batch_loads_merge_base_quest_saves() -> Result<(), String> {
        let loaded =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        // Active production definitions captured on e2750951 and 6ed77c6.
        let saved = [
            (
                "oteryn:quest.bigfoot_s_burden_quest",
                hash(b"5ec0c3c6eb10e5876e39fd742b9fa39905980b2d81cea8077116aef91f873258"),
            ),
            (
                "oteryn:quest.dangerous_depths_quest",
                hash(b"b19e1d3f99ecdaf123501f7ba3a54ca184be811b7e4e6a9f8c6f3307f32a0acb"),
            ),
            (
                "oteryn:quest.hunting_for_tokens",
                hash(b"2d9c2d53f7ad233d907fd87905dd9686aa5ba0c7b170e9a365b9ec056cec4a4a"),
            ),
            (
                "oteryn:quest.killing_in_the_name_of_quest",
                hash(b"eec799aef21078c75e2e7ffaabab6e71f8c59f9310d376854f9bbe9ab57ddab5"),
            ),
            (
                "oteryn:quest.rift_warrior_outfits_quest",
                hash(b"c78651384e378afe5e740ecccbbd20354a80c4baf1abf6190fae1d21247c1a94"),
            ),
            (
                "oteryn:quest.spike_task",
                hash(b"056a2e30ee5ff71b52331a31967a02804df035b2f8b0befe321d8869809829bb"),
            ),
            (
                "oteryn:quest.wrath_of_the_emperor_quest",
                hash(b"2956758279011af614d2ef72d62625dfa7532a8788fdc04ac9d9bbbf46c48e86"),
            ),
            (
                "oteryn:quest.bigfoot_s_burden_quest",
                hash(b"91fe6ba3798095b75eed90c90ed2db0985dae1549dd4923ccc53d070f31fe542"),
            ),
            (
                "oteryn:quest.hunting_for_tokens",
                hash(b"697aa47c5147077c4931644597aefe3ef96698212b6e1f4c84143d90d32a9592"),
            ),
            (
                "oteryn:quest.killing_in_the_name_of_quest",
                hash(b"4a317ee678707134f01b13b2bd781e299c7d781df6bb6efb644259f7b62085d3"),
            ),
            (
                "oteryn:quest.present_quest",
                hash(b"5d491ab6c563697f5d5318b0b9c3464878c505c7cb10c7a9f116cc712bddc859"),
            ),
            (
                "oteryn:quest.rift_warrior_outfits_quest",
                hash(b"2bea7fe1165bfca2838ecf0913dee9dbbe253b05e001f367ae19944a020abc49"),
            ),
            (
                "oteryn:quest.vampire_hunter_quest",
                hash(b"1c364b5af97b6e6a9bea86be0e9bed30a8778c234e49af4bf81d23977950931e"),
            ),
            (
                "oteryn:quest.wrath_of_the_emperor_quest",
                hash(b"1b0477703b4e5b6a3b0d31fbbc06f4c3f466db6f41cbca8d10d5935408eb0ea8"),
            ),
            (
                "oteryn:quest.wrath_of_the_emperor_quest",
                hash(b"542b939eb16b9ce3692470efa448e7a90e5dfc3e409061960aa894cb90fd3ba6"),
            ),
        ];
        let mut refused = Vec::new();
        for (quest, stored_hash) in saved {
            if catalogue.definition_hash(quest) != Some(stored_hash)
                && npc_rules::legacy_defaults(catalogue, quest, &stored_hash).is_none()
            {
                refused.push(quest);
            }
        }
        assert!(refused.is_empty(), "merge-base saves refused: {refused:?}");
        Ok(())
    }

    #[test]
    fn daily_bindings_retain_historical_npc_defaults_once() -> Result<(), String> {
        let loaded =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let mut catalogue = loaded.catalogue().clone();
        let before = catalogue.predecessors.clone();
        retain_daily_predecessors(&mut catalogue);
        assert_eq!(catalogue.predecessors, before);

        for (quest, pin, added_track) in [
            (
                BIGFOOT,
                hash(b"f4aea058bd9f28e4c1f12b44413cc4f37ad6ad8488246bc66626f8d7b497ddc8"),
                Some(BIGFOOT_CRYSTAL_PACKAGES),
            ),
            (
                DANGEROUS_DEPTHS,
                hash(b"b40749d3d6b71955c959b55b17a6041183beb23d80ac97e6ce96a5997ea25722"),
                None,
            ),
        ] {
            let (_, current) = catalogue
                .npc_legacy
                .get(quest)
                .ok_or("daily NPC defaults")?;
            let actual = npc_rules::legacy_defaults(&catalogue, quest, &pin)
                .ok_or("historical daily NPC defaults")?;
            let mut expected = current.clone();
            if let Some(track) = added_track {
                assert_eq!(expected.remove(track), Some(0));
            }
            assert_eq!(actual, &expected);
        }
        Ok(())
    }

    #[test]
    fn token_exchanges_keep_unfinished_published_saves_readable() -> Result<(), String> {
        let loaded =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        let mut rejected = Vec::new();
        for (quest, published) in [
            (
                "oteryn:quest.hunting_for_tokens",
                hash(b"f68593b143c5de45970b3a2375e9264d9781bc7968f59cc67c218b4e66cd05b3"),
            ),
            (
                "oteryn:quest.rift_warrior_outfits_quest",
                hash(b"c78651384e378afe5e740ecccbbd20354a80c4baf1abf6190fae1d21247c1a94"),
            ),
        ] {
            assert_ne!(catalogue.definition_hash(quest), Some(published));
            if npc_rules::legacy_defaults(catalogue, quest, &published).is_none() {
                rejected.push(quest);
            }
        }
        assert!(rejected.is_empty(), "published saves refused: {rejected:?}");
        Ok(())
    }
    #[test]
    fn hunting_and_wrath_loaders_accept_published_saves() -> Result<(), String> {
        let loaded =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        for (quest, predecessor) in [
            (
                "oteryn:quest.killing_in_the_name_of_quest",
                hash(b"eec799aef21078c75e2e7ffaabab6e71f8c59f9310d376854f9bbe9ab57ddab5"),
            ),
            (
                "oteryn:quest.killing_in_the_name_of_quest",
                hash(b"a7f389a365008c76a903abdf77166d015d73d5824067df9b08a83d89d00d06c2"),
            ),
            (
                "oteryn:quest.killing_in_the_name_of_quest",
                hash(b"c52fbe6ca8b4f44b34216ac7f1b1220cf101d4af00d8991fa45cabe4847a3294"),
            ),
            (
                "oteryn:quest.wrath_of_the_emperor_quest",
                hash(b"2956758279011af614d2ef72d62625dfa7532a8788fdc04ac9d9bbbf46c48e86"),
            ),
            (
                "oteryn:quest.wrath_of_the_emperor_quest",
                hash(b"58e9e5d6281350894a50b1903b1bce8e3bcc0c8f67d20407f7ef73ae8313a7cf"),
            ),
            (
                "oteryn:quest.wrath_of_the_emperor_quest",
                WRATH_BEFORE_ZALAMON_PREMIUM,
            ),
        ] {
            assert_ne!(catalogue.definition_hash(quest), Some(predecessor));
            let defaults = npc_rules::legacy_defaults(catalogue, quest, &predecessor)
                .ok_or("published predecessor missing")?;
            assert!(defaults.is_empty());
        }
        Ok(())
    }

    #[test]
    fn dragon_corpse_accepts_the_published_cave_pin() -> Result<(), String> {
        let loaded =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        let (quest, saved) = DRAGON_CORPSE_PREDECESSOR;
        assert_ne!(catalogue.definition_hash(quest), Some(saved));
        assert!(npc_rules::legacy_defaults(catalogue, quest, &saved).is_some());
        Ok(())
    }

    #[test]
    fn nomads_land_accepts_main_save_under_the_composed_tibia_tales_pin() -> Result<(), String> {
        let loaded =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let mut catalogue = loaded.catalogue().clone();
        let quest = "oteryn:quest.tibia_tales";
        let main = hash(b"8d75517e41359a25abea653c8fd44fa5b4d2768c1470d9acaa9442b73f543065");
        assert_eq!(
            tibia_tales_before_fountain(&catalogue),
            Some(TIBIA_TALES_WITH_ARITO_ENTRANCE)
        );
        // Both reconstructions strip both addition sets; Lions Rock stays admitted below.
        assert_eq!(
            before_hidden_threats(&catalogue),
            Some(TIBIA_TALES_WITH_ARITO_ENTRANCE)
        );
        assert!(
            npc_rules::legacy_defaults(&catalogue, quest, &TIBIA_TALES_WITHOUT_ARITO_REFERRAL)
                .is_some()
        );
        assert!(
            npc_rules::legacy_defaults(&catalogue, quest, &TIBIA_TALES_WITHOUT_ARITO_REFERRAL)
                .is_some()
        );
        assert!(npc_rules::legacy_defaults(&catalogue, quest, &main).is_some());
        for (successor, accepted) in [
            (TIBIA_TALES_TRAIN_SUCCESSOR, true),
            (TIBIA_TALES_WITHOUT_ARITO_REFERRAL, true),
            (TIBIA_TALES_WITH_LIONS_ROCK, true),
            (TIBIA_TALES_WITH_ARITO_ENTRANCE, true),
            (TIBIA_TALES_WITH_PHYSICAL_JOURNEYS, true),
            (TIBIA_TALES_WITH_ARITOS_TASK, true),
            ([0x5a; 32], false),
        ] {
            catalogue.predecessors.remove(quest);
            catalogue.hashes.insert(quest.into(), successor);
            retain_predecessors(&mut catalogue);
            assert_eq!(
                npc_rules::legacy_defaults(&catalogue, quest, &main).is_some(),
                accepted
            );
            assert_eq!(
                npc_rules::legacy_defaults(&catalogue, quest, &TIBIA_TALES_TRAIN_SUCCESSOR)
                    .is_some(),
                matches!(
                    successor,
                    TIBIA_TALES_WITHOUT_ARITO_REFERRAL
                        | TIBIA_TALES_WITH_LIONS_ROCK
                        | TIBIA_TALES_WITH_ARITO_ENTRANCE
                        | TIBIA_TALES_WITH_PHYSICAL_JOURNEYS
                        | TIBIA_TALES_WITH_ARITOS_TASK
                )
            );
            assert_eq!(
                npc_rules::legacy_defaults(&catalogue, quest, &TIBIA_TALES_WITHOUT_ARITO_REFERRAL)
                    .is_some(),
                matches!(
                    successor,
                    TIBIA_TALES_WITH_LIONS_ROCK
                        | TIBIA_TALES_WITH_ARITO_ENTRANCE
                        | TIBIA_TALES_WITH_PHYSICAL_JOURNEYS
                        | TIBIA_TALES_WITH_ARITOS_TASK
                )
            );
        }
        Ok(())
    }

    #[test]
    fn package_accepts_main_grave_danger_pin_as_predecessor() -> Result<(), String> {
        let loaded =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        let grave = "oteryn:quest.grave_danger_quest";
        let main = hash(b"9f3e5b1cb514d0aa4c8b475fd041fc61910791a53da2ce3ebd1cc80c9d31d2ab");
        assert_ne!(catalogue.definition_hash(grave), Some(main));
        let defaults = catalogue
            .declared_tracks()
            .filter(|track| track.quest == grave)
            .map(|track| (track.key.clone(), track.initial))
            .collect();
        assert_eq!(
            npc_rules::legacy_defaults(catalogue, grave, &main),
            Some(&defaults)
        );
        assert!(
            npc_rules::legacy_defaults(
                catalogue,
                grave,
                &hash(b"5054575cd55c76480522bdc31bab711873fc7dd859b3832d4bcacbeeede0259e"),
            )
            .is_some()
        );
        Ok(())
    }

    #[test]
    fn hero_of_rathleton_retains_the_pre_npc_defaults() -> Result<(), String> {
        let loaded =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        let quest = "oteryn:quest.hero_of_rathleton_quest";
        let pre_npc = npc_rules::legacy_definition_hash(catalogue, quest).ok_or(quest)?;
        let expected = [
            ("chosen-source/hero_of_rathleton_quest/s1", 0),
            ("chosen-source/hero_of_rathleton_quest/s1/visited/entry", 0),
            ("chosen-source/hero_of_rathleton_quest/s2", 0),
            ("chosen-source/hero_of_rathleton_quest/s3", 0),
            ("chosen-source/hero_of_rathleton_quest/s3/visited/entry", 0),
            ("hero_rathleton/access_door", 0),
            ("questpc7/hero/constructs", -1),
            ("questpc7/hero/maxxen", -1),
            ("questpc7/hero/programme", -1),
            ("questpc7/hero/shared-trials", -1),
            ("storage/24850", 0),
        ]
        .into_iter()
        .map(|(track, value)| (format!("oteryn:quest-progress/{track}"), value))
        .collect();
        for pin in [pre_npc, HERO_OF_RATHLETON_PRE_NPC] {
            assert_eq!(
                npc_rules::legacy_defaults(catalogue, quest, &pin),
                Some(&expected)
            );
        }
        Ok(())
    }

    #[test]
    fn source_routes_keep_exact_main_quest_pins() -> Result<(), String> {
        let loaded =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        for &(quest, saved) in SOURCE_ROUTE_PREDECESSORS {
            let current = catalogue.definition_hash(quest).ok_or(quest)?;
            if current != saved {
                assert!(
                    npc_rules::legacy_defaults(catalogue, quest, &saved).is_some(),
                    "{quest}"
                );
            }
            let mut unrelated = saved;
            unrelated[0] ^= 1;
            assert!(
                npc_rules::legacy_defaults(catalogue, quest, &unrelated).is_none(),
                "{quest}"
            );
        }
        Ok(())
    }

    #[test]
    fn brotherhood_preserves_the_definition_for_existing_death_dealers() -> Result<(), String> {
        let loaded =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let quest = "oteryn:quest.brotherhood_outfits_quest";
        let previous = BROTHERHOOD_BEFORE_DREAD_LORD;
        assert_ne!(loaded.catalogue().definition_hash(quest), Some(previous));
        let defaults = npc_rules::legacy_defaults(loaded.catalogue(), quest, &previous)
            .ok_or("published Brotherhood definition is no longer admitted")?;
        assert_eq!(
            defaults.get("oteryn:quest-progress/quest/u7_9/brotherhood_outfits/door"),
            Some(&0)
        );
        Ok(())
    }

    #[test]
    fn donor_quest_saved_voodoo_and_venore_pins_remain_admitted() -> Result<(), String> {
        let loaded =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        for (quest, predecessor) in [
            (
                "oteryn:quest.authored.venore_daily_tasks_quest",
                hash(b"ef8a4b6d2a00bac0fe4ac8db70d91b81ce31bc68c27924539079714bbdbe15e3"),
            ),
            (
                "oteryn:quest.authored.voodoo_doll_quest",
                hash(b"99642b43c08d8bba83b6eac982a1a0da4fd67c054dad406fd473c1645bb78721"),
            ),
        ] {
            assert!(
                npc_rules::legacy_defaults(catalogue, quest, &predecessor).is_some(),
                "source-era progress at the requested base must remain admitted: {quest}"
            );
        }
        Ok(())
    }

    #[test]
    fn new_frontier_native_and_authored_routes_keep_saved_progress() -> Result<(), String> {
        let quest = "oteryn:quest.the_new_frontier_quest";
        let native = loader::lower_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let native = native.catalogue();
        assert_eq!(
            native.definition_hash(quest),
            Some(NEW_FRONTIER_TRAIN5_NATIVE_PIN)
        );
        for pin in [
            NEW_FRONTIER_NATIVE_PIN,
            NEW_FRONTIER_SOURCE_PIN,
            NEW_FRONTIER_NATIVE_PREDECESSORS.1,
            hash(b"814bc54103a2a42287b0518b2d56cdf2b319945eb0226f083c72b880866cacd0"),
        ] {
            assert!(npc_rules::legacy_defaults(native, quest, &pin).is_some());
        }
        let authored =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let authored = authored.catalogue();
        assert_eq!(
            authored.definition_hash(quest),
            Some(NEW_FRONTIER_TRAIN5_PIN)
        );
        for pin in [
            NEW_FRONTIER_AUTHORED_PIN,
            NEW_FRONTIER_PRE_HORIZONS_PIN,
            NEW_FRONTIER_PRE_ARENA_PIN,
        ] {
            assert!(npc_rules::legacy_defaults(authored, quest, &pin).is_some());
        }
        Ok(())
    }

    #[test]
    fn reviewed_package_keeps_exact_published_definition_pins() -> Result<(), String> {
        let loaded =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();

        for &(quest, current, previous) in DAILY_PREDECESSORS {
            assert_eq!(catalogue.definition_hash(quest), Some(current), "{quest}");
            for pin in previous {
                assert_eq!(
                    npc_rules::legacy_defaults(catalogue, quest, pin),
                    Some(&Default::default()),
                    "{quest}"
                );
            }
        }
        for &(quest, refreshed, published) in CITATION_REFRESHES {
            let active = catalogue.definition_hash(quest);
            if active != Some(published)
                && (quest == "oteryn:quest.grave_danger_quest"
                    || CONTENT_TRAIN_SUCCESSORS
                        .iter()
                        .any(|&(owner, _, train)| owner == quest && active == Some(train)))
            {
                // These quests have since gained gameplay changes. Each citation
                // variant still resolves to the exact published predecessor.
                assert!(
                    npc_rules::legacy_defaults(catalogue, quest, &published).is_some(),
                    "{quest}"
                );
            } else {
                assert_eq!(active, Some(published), "{quest}");
            }
            for &citation in refreshed {
                assert_eq!(published_hash(quest, citation), published, "{quest}");
                let mut unrelated_revision = citation;
                unrelated_revision[0] ^= 1;
                assert_eq!(
                    published_hash(quest, unrelated_revision),
                    unrelated_revision
                );
            }
        }
        for &(quest, current, previous) in GAMEPLAY_PREDECESSORS
            .iter()
            .chain(AUTHORED_GAMEPLAY_PREDECESSORS)
        {
            // `retain` judges Tibia Tales by its definition before the fountain clock.
            let active = active_before_fountain(catalogue, quest);
            // `retain` accepts the railway unit pin of the Beregar quest by its definition
            // before the Pythius journey.
            let beregar_railway = quest == "oteryn:quest.the_hidden_city_of_beregar_quest"
                && beregar_before_journey(catalogue, false) == current;
            if AUTHORED_GAMEPLAY_PREDECESSORS
                .iter()
                .any(|&(owner, pin, _)| owner == quest && pin == current)
            {
                assert_eq!(active, Some(current), "{quest}");
            } else {
                assert!(
                    is_successor(quest, current, active) || beregar_railway,
                    "{quest}: {active:?}"
                );
            }
            let unit_pin = (beregar_railway || is_content_train_successor(quest, current, active))
                .then_some(current);
            for pin in previous.iter().copied().chain(unit_pin) {
                let actual = npc_rules::legacy_defaults(catalogue, quest, &pin);
                let defaults = if beregar_railway && pin == current {
                    // The q115 train 6 Pythius journey adds four tracks to the railway
                    // unit pin; the saved definition keeps every other track's initial
                    // (authored_bindings.rs).
                    catalogue
                        .declared_tracks()
                        .filter(|track| {
                            track.quest == quest
                                && !matches!(
                                    track.key.rsplit('/').next(),
                                    Some(
                                        "pythius_defeated"
                                            | "pythius_dungeon"
                                            | "pythius_fight"
                                            | "pythius_portal_open"
                                    )
                                )
                        })
                        .map(|track| (track.key.clone(), track.initial))
                        .collect()
                } else if pin == GRAVE_DANGER_PRE_ZELOS {
                    catalogue
                        .declared_tracks()
                        .filter(|track| track.quest == quest)
                        .map(|track| (track.key.clone(), track.initial))
                        .collect()
                } else if pin == TROLL_SABOTAGE_PRE_NPC {
                    [
                        (
                            "oteryn:quest-progress/quest/u8_2/troll_sabotage_quest/jump_timer"
                                .into(),
                            0,
                        ),
                        (
                            "oteryn:quest-progress/quest/u8_2/troll_sabotage_quest/questline"
                                .into(),
                            0,
                        ),
                    ]
                    .into()
                } else if quest == ASURA_PALACE && pin == ASURA_THREE_CHAMBER_PIN {
                    // q115 train 5 registers the three-chamber save with the track
                    // initials of its snapshot (authored_bindings.rs).
                    asura_three_chamber_defaults()?
                } else if pin == BEWITCHED_BEFORE_INGREDIENTS {
                    // q115 train 5 registers the save before the ingredient stages with
                    // the initials of every other Bewitched track (authored_bindings.rs).
                    catalogue
                        .declared_tracks()
                        .filter(|track| {
                            track.quest == quest
                                && !super::super::bewitched::ingredient_track(&track.key)
                        })
                        .map(|track| (track.key.clone(), track.initial))
                        .collect()
                } else {
                    Default::default()
                };
                if pin == super::super::reward_callbacks::OUTFIT_REWARDS_BEFORE_CITIZEN {
                    let historical = actual.ok_or("published Outfit defaults")?;
                    assert_eq!(historical.len(), 52);
                    assert_eq!(historical.get("oteryn:quest-progress/navigator"), Some(&-1));
                } else {
                    assert_eq!(actual, Some(&defaults), "{quest}");
                }
                let mut foreign = pin;
                foreign[0] ^= 1;
                assert!(npc_rules::legacy_defaults(catalogue, quest, &foreign).is_none());
            }
        }
        for &(quest, active, saved, replacement) in NPC_SNAPSHOT_PREDECESSORS {
            assert_eq!(
                active_before_fountain(catalogue, quest),
                Some(active),
                "{quest}"
            );
            let defaults = npc_rules::legacy_defaults(catalogue, quest, &replacement)
                .ok_or("replacement NPC snapshot defaults")?;
            assert!(!defaults.is_empty(), "{quest}");
            assert_eq!(
                npc_rules::legacy_defaults(catalogue, quest, &saved),
                Some(defaults),
                "{quest}"
            );
            let mut foreign = saved;
            foreign[0] ^= 1;
            assert!(npc_rules::legacy_defaults(catalogue, quest, &foreign).is_none());
        }
        Ok(())
    }

    #[test]
    fn native_quest_journeys_can_continue_saves_from_main() -> Result<(), String> {
        let loaded =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        for (quest, saved) in [
            (
                "oteryn:quest.too_hot_to_handle_quest",
                hash(b"c37288dbe48d92cf0b1ba0bb0a108d5690393d564beed3775be9b55583e0f2ae"),
            ),
            (
                "oteryn:quest.tower_defence_quest",
                hash(b"e83857acbdc70f0e3398417dd50fb1a0cae5d864dd580a6653dea645cd2f2a32"),
            ),
            ("oteryn:quest.troll_sabotage_quest", TROLL_SABOTAGE_PRE_NPC),
        ] {
            assert_ne!(loaded.catalogue().definition_hash(quest), Some(saved));
            assert!(
                npc_rules::legacy_defaults(loaded.catalogue(), quest, &saved).is_some(),
                "{quest}"
            );
        }
        Ok(())
    }

    #[test]
    fn accepts_every_changed_active_merge_base_pin() -> Result<(), String> {
        // Captured using load_embedded_quest_state at d4814672050acda4458f7d8129f351183df02b65.
        let saved = [
            (
                "oteryn:quest.authored.hive_born_world_change",
                hash(b"9db34a9d74b69bc46f47b39bfe3665cb009826d55cc02df1c5f9fee078fd12b6"),
            ),
            (
                "oteryn:quest.brotherhood_outfits_quest",
                hash(b"4269816e523e2daa58821cadf770d45b98da24e8d149800499f151904dee2905"),
            ),
            (
                "oteryn:quest.deeper_fibula_quest",
                hash(b"cf4bbe71022ae339892baec90149fb287837d1ae9736cc70f4b27fdd7cb22088"),
            ),
            (
                "oteryn:quest.demon_helmet_quest",
                hash(b"d8dc7ff3be9461581bca7600168cf4ee5de64d90e1ff622e52cabd7309a06028"),
            ),
            (
                "oteryn:quest.demon_oak",
                hash(b"057ad49a3c234eed32bb2eec994e78225d67424ba67796d099844eaa3d454a8e"),
            ),
            (
                "oteryn:quest.dream_warrior_outfits_quest",
                hash(b"549d02b6c708850ac156f8c1bda5211cae5ecf4b1cc4a12cf9e512278d4c191f"),
            ),
            (
                "oteryn:quest.dreamer_s_challenge_quest",
                hash(b"96bb73ad6a5a0e319707484af264d9d6ac48b3d7b5abdd767e7cdae115dc8d8c"),
            ),
            (
                "oteryn:quest.ferumbras_ascension_quest",
                hash(b"2c5453b476d04277fef5fcb9a0816805c039d3361eea70bf28ffda1846693c8f"),
            ),
            (
                "oteryn:quest.forgotten_knowledge_quest",
                hash(b"4c96930f43d73c762b1f0e546c0f71aa11a24a504fbde760e03327b4e0db74ce"),
            ),
            (
                "oteryn:quest.grimvale_quest",
                hash(b"8485475de7287c1d16beffe6e14612fac04e2c8717c5c25ffb49012ea79d4de8"),
            ),
            (
                "oteryn:quest.hot_cuisine_quest",
                hash(b"d34cbfa3109adfc1d61e4ad871a88c097329b1510ed414d85dfbe8d590b5f4f2"),
            ),
            (
                "oteryn:quest.hunting_for_tokens",
                hash(b"f68593b143c5de45970b3a2375e9264d9781bc7968f59cc67c218b4e66cd05b3"),
            ),
            (
                "oteryn:quest.hydra_egg_quest",
                hash(b"78c0d4800b0094afbdf9a91ad444c7b8adbad1b2c6c5d8b3b48602837c69ffca"),
            ),
            (
                "oteryn:quest.nightmare_outfits_quest",
                hash(b"34b34208aeb0321bb2a60bb20de7521a3485153d0338c1e8b71269c22e836d9d"),
            ),
            (
                "oteryn:quest.outfit_and_addon_quests",
                hash(b"ce65daca1c0a3c499c3f23fe60ae01aeb517e1aaea4689022c055971de786e6f"),
            ),
            (
                "oteryn:quest.sam_s_old_backpack_quest",
                hash(b"e618fcebed1f65d871a0228c3f508c8fa74abae80f6c162585dda4dcff2e0364"),
            ),
            (
                "oteryn:quest.steal_from_thieves_quest",
                hash(b"ba0a6aa9a34a16c8e56ae191d6af5fbe3ce07928fafbeb50fffeeaf97b4f2672"),
            ),
            (
                "oteryn:quest.the_ape_city_quest",
                hash(b"18884601e04fc41671d5b24abc67f63cc0cf234813bc1f967ab24297871d1e05"),
            ),
            (
                "oteryn:quest.the_beginning_quest",
                hash(b"2b72c6adf88ff455b53f305bc0f8f35912a8de6fd520222a26bfc0e574e93852"),
            ),
            (
                "oteryn:quest.the_first_dragon_quest",
                hash(b"2000974093d7ce811040df0d025f3e725f0a624e5bb6f8c8fdccbda8c1e3dd66"),
            ),
        ];
        let loaded =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        let mut missing = Vec::new();
        for (quest, pin) in saved {
            if catalogue.definition_hash(quest) != Some(pin)
                && npc_rules::legacy_defaults(catalogue, quest, &pin).is_none()
            {
                missing.push(quest);
            }
        }
        assert!(
            missing.is_empty(),
            "unrecognized merge-base saves: {missing:?}"
        );
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn corrected_rewards_accept_published_character_progress() -> Result<(), String> {
    let state = super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = state.catalogue();
    let hero = "oteryn:quest.hero_of_rathleton_quest";
    assert_eq!(
        catalogue.definition_hash(hero),
        Some(HERO_OF_RATHLETON_SHARED_TRIALS)
    );
    assert_eq!(
        super::npc_rules::legacy_defaults(
            catalogue,
            hero,
            &HERO_OF_RATHLETON_BEFORE_REWARD_CORRECTION,
        ),
        Some(&Default::default())
    );
    let outfit = "oteryn:quest.outfit_and_addon_quests";
    assert_eq!(
        catalogue.definition_hash(outfit),
        Some(OUTFITS_WITH_DRUID_GRIFFINCLAW)
    );
    assert_eq!(
        super::npc_rules::legacy_defaults(catalogue, outfit, &OUTFITS_BEFORE_SHAMAN_ADDONS),
        Some(&Default::default())
    );
    Ok(())
}

#[cfg(test)]
#[test]
fn troll_sabotage_accepts_staging_character_progress() -> Result<(), String> {
    let loaded = super::loader::load_embedded_quest_state("troll-sabotage-predecessor")
        .map_err(|error| format!("{error:?}"))?;
    let saved = hash(b"d21062c47e89ef2ed8ce2a3a73c505a8e0e0beb710aeb3ed8d99af3d04f79d51");
    let defaults = super::npc_rules::legacy_defaults(
        loaded.catalogue(),
        "oteryn:quest.troll_sabotage_quest",
        &saved,
    )
    .ok_or("Troll Sabotage staging predecessor")?;
    assert!(defaults.is_empty());
    Ok(())
}

#[cfg(test)]
#[test]
fn train_four_accepts_staging_successor_saves() -> Result<(), String> {
    let state = super::loader::load_embedded_quest_state("train-four-staging-successor")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = state.catalogue();
    // Unfinished saves written on staging carry the earlier train successor of the
    // same unit pin; the writer accepts only the active hash or a listed predecessor.
    for (quest, staging) in [
        (
            "oteryn:quest.the_rookie_guard_quest",
            hash(b"c4b9cdca70ca0d3a9567c1eb5b95f151f877f15e1151d16aabb105fc0c6489c3"),
        ),
        (
            "oteryn:quest.the_inquisition_quest",
            hash(b"4a94af602928fe9581150b4d1ace34719a0f5ba5f2ec7518d98c4dcdaad7513a"),
        ),
    ] {
        assert_ne!(catalogue.definition_hash(quest), Some(staging), "{quest}");
        assert_eq!(
            super::npc_rules::legacy_defaults(catalogue, quest, &staging),
            Some(&Default::default()),
            "{quest}"
        );
    }
    Ok(())
}
