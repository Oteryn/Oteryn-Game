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

const PUBLISHED_GRAVE_DANGER_LIVE: DefinitionHash =
    hash(b"286f3e0a4fdaff0ae2a14494889fe2d3492c5bbd4d8668a4f9b2cdaa48e37e7e");

const HERO_OF_RATHLETON_PRE_NPC: DefinitionHash =
    hash(b"cab96523f101dda9dea22ea0b0c6b3a88054c5c5f71949e5f93f205fac1495f6");

const TROLL_SABOTAGE_PRE_NPC: DefinitionHash =
    hash(b"f20fac3b939f0dbc0553079fd2894eb82c2e098e82944370cfecf0c150c49d96");

// A canonical citation can change when a different quest in its definition shard is
// edited. For these exact citation-only refreshes, keep the published save identity.
const CITATION_REFRESHES: &[(&str, &[DefinitionHash], DefinitionHash)] = &[
    // 7b refreshed the canonical definition shards in unchanged World and death plans.
    (
        "oteryn:quest.authored.chakoya_iceberg_mini_world_change",
        &[hash(
            b"d20d2fb66a9c844a6b8cc18e4d752dfa567812d0cb646e7dcbf7d026ce57952f",
        )],
        hash(b"7fe3e9a53f0506dce4db177fbffbf995d3a7b5c30f6ae1650910ecff9acf05ce"),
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
        &[hash(
            b"ff6592b450f3109f26b747d2eb5716504b4e9c7ccc01ebe86a3b219e9f2aecd1",
        )],
        hash(b"17d1d5c6239e5a9b23e4fdaa6ee89231368e507ced80608c055b9f66ede55ebb"),
    ),
    (
        "oteryn:quest.giant_smithhammer_quest",
        &[hash(
            b"e39d95544d44880af493fb7011a1a6f581d157232be7973057dcde3949ef4f97",
        )],
        hash(b"4242553063eec3ce16dd533c848c3f6a5cd716943b713c53a713ff42d8c80ce1"),
    ),
    (
        "oteryn:quest.goblin_merchant_quest",
        &[hash(
            b"87a062b9d364b343b206b5ed38e835aeba5ceb0f0e030576ec61a7cbf639ad6a",
        )],
        hash(b"52f34079861497c5687b92fc1b02cc48bfd5072af466ca308c112c946c25f81f"),
    ),
    (
        "oteryn:quest.grave_danger_quest",
        &[hash(
            b"0149c40d94a189160636776c3eaeb92844dc6883c7388b02bd0ee83c3f235956",
        )],
        hash(b"d1cdf6655a94744e239e485b9051f8e7d073be20d228a64e2fd1e19eda40840a"),
    ),
    (
        "oteryn:quest.grave_danger_quest",
        &[hash(
            b"ea0a6d7a154a8541f4706063afac7c684d2ab39b8f158cd6dbabef79b2c47761",
        )],
        GRAVE_DANGER_PRE_ZELOS,
    ),
    (
        "oteryn:quest.grave_danger_quest",
        &[hash(
            b"5c6e9bc04b7dc5881f879e073bf3165d452e599d3633b64416cf1f611ac9523d",
        )],
        GRAVE_DANGER_PRE_ZELOS,
    ),
    (
        "oteryn:quest.grimvale_quest",
        &[hash(
            b"ae4cb622311ef949509f21131e04d755e8664e1569095336315b2f517ff9fcac",
        )],
        hash(b"d5d2674b5443b88874c4b864bc012815adc5ef6d89d99da93f00e72dc63525cd"),
    ),
    (
        "oteryn:quest.grimvale_quest",
        &[hash(
            b"8d5144f88d2889bd95d34648f36383a90b0bda712e4bd2f2b40d0256f0f854cd",
        )],
        hash(b"8485475de7287c1d16beffe6e14612fac04e2c8717c5c25ffb49012ea79d4de8"),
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
        &[hash(
            b"11eb9d299865b29402a774cf752b6dcadd66db2b04df9539457c9ea55c9c65fa",
        )],
        hash(b"a12ba535924a59362bc81815385cc2164cd29b0a666f71c94340ff98a5a3970d"),
    ),
    (
        "oteryn:quest.heart_of_destruction_quest",
        &[hash(
            b"d4edc7d6010986c505e3a5cbe11596ebe3cf60a962abc2bafdcb27508fd3898e",
        )],
        hash(b"4d4d919cff9c211b7996f838cf149b5ce8ea2437509eb323b65eaf8535d3cb5f"),
    ),
    (
        "oteryn:quest.hero_of_rathleton_quest",
        &[hash(
            b"5eb6af3e19c7b4f16cf7299281989d400c31e25fd4d04de7f2db4c27af3300b1",
        )],
        hash(b"64adbc090f3a6fb5d23717f20df5a460637154420ef736f9c01d710d5f4a0867"),
    ),
    (
        "oteryn:quest.hero_of_rathleton_quest",
        &[hash(
            b"8395212c1ba468cb27802cf62a6235028b8b4500f9b4bcb053711bfda65fef1d",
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
        &[hash(
            b"f6ac5ee5cc728e9d470d405b4ff0bb13cddf40105dca8726058804139bd4bc77",
        )],
        hash(b"0863383d44e7c74131f8d5424156f50df17a5ceb675eeb1be02218b288ebeadc"),
    ),
    (
        "oteryn:quest.hydra_egg_quest",
        &[hash(
            b"15c20041a1cc64224322050b8af47c6eb623d682897a6fc8c18224bb9da17035",
        )],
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
        ],
        hash(b"d1cdf6655a94744e239e485b9051f8e7d073be20d228a64e2fd1e19eda40840a"),
    ),
    (
        "oteryn:quest.hydra_egg_quest",
        &[
            hash(b"4ccce72f5f05d84b3b7d08d6700eeb4870b3eb1fe51035c9a365a5eb8ce157ef"),
            hash(b"1340761bfbdacd2e05b795c423e911fd1f02ee51a231dde935656d42ac65e32b"),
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
        &[hash(
            b"f870f9bd8e845b28554a6cfc7d2b09a917de46b7ae302b7bbc882447806faa59",
        )],
        FORGOTTEN_KNOWLEDGE_PREMIUM,
    ),
    (
        "oteryn:quest.formogar_mine_hoist",
        &[hash(
            b"5793c69f3f4292f99562de63251de77d79b564b279722c73ed9bc99fbd90f228",
        )],
        hash(b"17d1d5c6239e5a9b23e4fdaa6ee89231368e507ced80608c055b9f66ede55ebb"),
    ),
    (
        "oteryn:quest.giant_smithhammer_quest",
        &[hash(
            b"31d63448cc3ba6af1d86ae5ea4682621d67d4bdde20120c553a017565ae63870",
        )],
        hash(b"4242553063eec3ce16dd533c848c3f6a5cd716943b713c53a713ff42d8c80ce1"),
    ),
    (
        "oteryn:quest.goblin_merchant_quest",
        &[hash(
            b"070c30d713634e576dd534b627fab88bf309a04644fc2a6f57c15a70bc35fa01",
        )],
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
        &[hash(
            b"cbfafe208ac50b4388b7aa17eaa5bcd00fe8c67f3d69a6c9c7d7edb93816ffc3",
        )],
        hash(b"a12ba535924a59362bc81815385cc2164cd29b0a666f71c94340ff98a5a3970d"),
    ),
    (
        "oteryn:quest.heart_of_destruction_quest",
        &[hash(
            b"becbc71413ab034487e7d52d9875296d87b69c56f7c4ed9260285d9b0de6dbc7",
        )],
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
        &[hash(
            b"5c9939ebcf500ec027b7a75de3c18e375aab90bc98cdbc27fd7f65e328001863",
        )],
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
    // 7b refreshed the canonical definition shards in unchanged World and death plans.
    (
        "oteryn:quest.ferumbras_ascension_quest",
        &[hash(
            b"cfbe0f34f479cd65636e04cb2b29c1c9b5d27500ea7a4d9c4100761ae3fbfa18",
        )],
        hash(b"e612ad0f379b601b86b10d7c2b46d8e8ac7ce64c828cc12c5e4d686b9bf49620"),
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
        &[hash(
            b"ff6592b450f3109f26b747d2eb5716504b4e9c7ccc01ebe86a3b219e9f2aecd1",
        )],
        hash(b"17d1d5c6239e5a9b23e4fdaa6ee89231368e507ced80608c055b9f66ede55ebb"),
    ),
    (
        "oteryn:quest.giant_smithhammer_quest",
        &[hash(
            b"e39d95544d44880af493fb7011a1a6f581d157232be7973057dcde3949ef4f97",
        )],
        hash(b"4242553063eec3ce16dd533c848c3f6a5cd716943b713c53a713ff42d8c80ce1"),
    ),
    (
        "oteryn:quest.goblin_merchant_quest",
        &[hash(
            b"87a062b9d364b343b206b5ed38e835aeba5ceb0f0e030576ec61a7cbf639ad6a",
        )],
        hash(b"52f34079861497c5687b92fc1b02cc48bfd5072af466ca308c112c946c25f81f"),
    ),
    (
        "oteryn:quest.grave_danger_quest",
        &[hash(
            b"784168195dd16ec7cd1007cb17ce8362cfaec1fd0bc37737e3a6c6e2eae6c27d",
        )],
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
        &[hash(
            b"11eb9d299865b29402a774cf752b6dcadd66db2b04df9539457c9ea55c9c65fa",
        )],
        hash(b"a12ba535924a59362bc81815385cc2164cd29b0a666f71c94340ff98a5a3970d"),
    ),
    (
        "oteryn:quest.heart_of_destruction_quest",
        &[hash(
            b"d4edc7d6010986c505e3a5cbe11596ebe3cf60a962abc2bafdcb27508fd3898e",
        )],
        hash(b"4d4d919cff9c211b7996f838cf149b5ce8ea2437509eb323b65eaf8535d3cb5f"),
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
        &[hash(
            b"f6ac5ee5cc728e9d470d405b4ff0bb13cddf40105dca8726058804139bd4bc77",
        )],
        hash(b"0863383d44e7c74131f8d5424156f50df17a5ceb675eeb1be02218b288ebeadc"),
    ),
    (
        "oteryn:quest.hydra_egg_quest",
        &[hash(
            b"15c20041a1cc64224322050b8af47c6eb623d682897a6fc8c18224bb9da17035",
        )],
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
        ],
        hash(b"d1cdf6655a94744e239e485b9051f8e7d073be20d228a64e2fd1e19eda40840a"),
    ),
    (
        "oteryn:quest.hydra_egg_quest",
        &[
            hash(b"4ccce72f5f05d84b3b7d08d6700eeb4870b3eb1fe51035c9a365a5eb8ce157ef"),
            hash(b"1340761bfbdacd2e05b795c423e911fd1f02ee51a231dde935656d42ac65e32b"),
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
        &[hash(
            b"f870f9bd8e845b28554a6cfc7d2b09a917de46b7ae302b7bbc882447806faa59",
        )],
        FORGOTTEN_KNOWLEDGE_PREMIUM,
    ),
    (
        "oteryn:quest.formogar_mine_hoist",
        &[hash(
            b"5793c69f3f4292f99562de63251de77d79b564b279722c73ed9bc99fbd90f228",
        )],
        hash(b"17d1d5c6239e5a9b23e4fdaa6ee89231368e507ced80608c055b9f66ede55ebb"),
    ),
    (
        "oteryn:quest.giant_smithhammer_quest",
        &[hash(
            b"31d63448cc3ba6af1d86ae5ea4682621d67d4bdde20120c553a017565ae63870",
        )],
        hash(b"4242553063eec3ce16dd533c848c3f6a5cd716943b713c53a713ff42d8c80ce1"),
    ),
    (
        "oteryn:quest.goblin_merchant_quest",
        &[hash(
            b"070c30d713634e576dd534b627fab88bf309a04644fc2a6f57c15a70bc35fa01",
        )],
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
        &[hash(
            b"cbfafe208ac50b4388b7aa17eaa5bcd00fe8c67f3d69a6c9c7d7edb93816ffc3",
        )],
        hash(b"a12ba535924a59362bc81815385cc2164cd29b0a666f71c94340ff98a5a3970d"),
    ),
    (
        "oteryn:quest.heart_of_destruction_quest",
        &[hash(
            b"becbc71413ab034487e7d52d9875296d87b69c56f7c4ed9260285d9b0de6dbc7",
        )],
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
        &[hash(
            b"5c9939ebcf500ec027b7a75de3c18e375aab90bc98cdbc27fd7f65e328001863",
        )],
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
];

type GameplayPredecessors = (&'static str, DefinitionHash, &'static [DefinitionHash]);

const NEW_FRONTIER_SOURCE_PIN: DefinitionHash =
    hash(b"e947f2485cdf2c3094ba301e71369a208d98b017d08aef8e727705a992b6f0be");
const NEW_FRONTIER_AUTHORED_PIN: DefinitionHash =
    hash(b"01379af8fd71e9cd2d6fcdc60ded0350a0e24dac00136fa09a5a736d8eab6963");
const NEW_FRONTIER_NATIVE_PIN: DefinitionHash =
    hash(b"814bc54103a2a42287b0518b2d56cdf2b319945eb0226f083c72b880866cacd0");
const BATTLE_MAGE_TRAIN_PIN: DefinitionHash =
    hash(b"bf24b693b8465b1fec5abb34015bfba0de01da69addd023156ec598fdf14ebb7");
const ICE_ISLANDS_TRAIN_PIN: DefinitionHash =
    hash(b"2eb05dabef70f2009581381cb23fa2bd3c4cbd966b59dcc8fe36358587b0f9c0");
// The native route is also loaded without authored bindings. Keep its exact predecessor.
const NEW_FRONTIER_NATIVE_PREDECESSORS: GameplayPredecessors = (
    "oteryn:quest.the_new_frontier_quest",
    hash(b"61034f9e3365c8817d659f8ffa59a0f21e404d2a41dfc6099a48a5cedd71018f"),
    &[NEW_FRONTIER_SOURCE_PIN],
);

// The staging survey and chamber tracks keep their previous save identity.
const CHAKOYA_ICEBERG_PREDECESSORS: GameplayPredecessors = (
    "oteryn:quest.authored.chakoya_iceberg_mini_world_change",
    hash(b"7fe3e9a53f0506dce4db177fbffbf995d3a7b5c30f6ae1650910ecff9acf05ce"),
    &[hash(
        b"dcc9003ce8adaa91ab3c64f09d851ad985a939736cee59f41af9d89340d9c8e4",
    )],
);

// These definitions changed gameplay. Preserve their exact saved pins and keep the
// new rules bound to the new hash. Existing absent-track defaults did not change.
const GAMEPLAY_PREDECESSORS: &[GameplayPredecessors] = &[
    // Current main at e2750951e and the exact restored World route successors.
    (
        "oteryn:quest.authored.magic_sword_quest",
        hash(b"b4c39f0264af5ac1d290b16d312f3d836f016120b222155c52fecac8d9a3851a"),
        &[hash(
            b"be324e0177ccefdfb5275e84ebebcd7a420128b352aadb233b8a2508a6f72dcf",
        )],
    ),
    (
        "oteryn:quest.the_gravedigger_of_drefia_quest",
        hash(b"35fe5d0a0cff3a0feee0c14d2d1c8a81bc1c86a3f676a450a33903202d0c7586"),
        &[hash(
            b"08c3c13a5037239a0a9d19a9b41f8b4ac6846d4569fe74897edbd10bc36a50d2",
        )],
    ),
    (
        "oteryn:quest.troll_sabotage_quest",
        hash(b"d21062c47e89ef2ed8ce2a3a73c505a8e0e0beb710aeb3ed8d99af3d04f79d51"),
        &[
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
        hash(b"610d37ee99a353c9a5cb00020f3d425e1e8fe72df4b585878968abfb559a6445"),
        &[hash(
            b"97f814314ddbe2aa7ca889e426f88d64c8fc38f83ae1bb753ddd9c23f18923bf",
        )],
    ),
    (
        "oteryn:quest.oramond_quest",
        hash(b"2ce10b7b1e032998e034a19a1b352a487354a9d2f9a6c7fa4c546ac6fecfbb20"),
        &[hash(
            b"8ffb414209f642f1fe046e244768457c3d68225e289eb20720edb38c25c19ed6",
        )],
    ),
    CHAKOYA_ICEBERG_PREDECESSORS,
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
        "oteryn:quest.grimvale_quest",
        GRIMVALE_INVESTIGATION_UNIT,
        &[
            hash(b"8485475de7287c1d16beffe6e14612fac04e2c8717c5c25ffb49012ea79d4de8"),
            hash(b"4fb22937877e3de361938b3dc7358b9bb98f799341987579ec56e4f54063a819"),
        ],
    ),
    (
        "oteryn:quest.hero_of_rathleton_quest",
        hash(b"64adbc090f3a6fb5d23717f20df5a460637154420ef736f9c01d710d5f4a0867"),
        &[
            hash(b"a124f146976b28bfedba9bf73d43e425fed9267ba60e7c23a523faba0bd11b38"),
            hash(b"f8ff19d70263a9ff55e179bd0147b862d6ed07b1ecd087948a718161849a2f95"),
        ],
    ),
    (
        "oteryn:quest.grimvale_quest",
        GRIMVALE_ANCIENT_FEUD,
        &[GRIMVALE_PRE_ANCIENT_FEUD, GRIMVALE_SHAMAN_TREASURE_PIN],
    ),
    (
        "oteryn:quest.nightmare_outfits_quest",
        hash(b"dc94a505cae469502aacecb2886cf794f483a0a5082583c9c9fdf505f592bca2"),
        &[
            hash(b"34b34208aeb0321bb2a60bb20de7521a3485153d0338c1e8b71269c22e836d9d"),
            hash(b"a124f146976b28bfedba9bf73d43e425fed9267ba60e7c23a523faba0bd11b38"),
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
        hash(b"560e2cb95ccf06be5cbc689445bf6f406f75da1b8ced23eb14692b496d0307fa"),
        &[
            hash(b"3a2bed41e189d53d5eb195530401b20a51e0635e0ae35c7ce4825d3ec0403755"),
            hash(b"4b8694d760896a03fd774cac416fb65bc82f3277affb5a2c208b6742789d431f"),
            hash(b"2000974093d7ce811040df0d025f3e725f0a624e5bb6f8c8fdccbda8c1e3dd66"),
        ],
    ),
    (
        "oteryn:quest.the_rookie_guard_quest",
        hash(b"e828f15c1538831507264dd6d1b330da076875282e57110da731e3c5b19eafee"),
        &[hash(
            b"4e6257a901d88e1fa948a159e6bbfa135fc926bea4193410428a673440beaf30",
        )],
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
        hash(b"4a22d6fc365d36435dd7805abddc6c90fd88ac273cd39fb3d2f4aa98e5aa7201"),
        &[hash(
            b"057ad49a3c234eed32bb2eec994e78225d67424ba67796d099844eaa3d454a8e",
        )],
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
            hash(b"5054575cd55c76480522bdc31bab711873fc7dd859b3832d4bcacbeeede0259e"),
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
    (
        "oteryn:quest.the_thieves_guild_quest",
        hash(b"33d25a33aa923a7ef18664d529e7dbfb87bef7a00a32cd696d5ffb4fefc5b616"),
        &[hash(
            b"11c7dc44cf1e00ccd7e4073c3cc933f8de33985b5637959e18fd93f076ab4eac",
        )],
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
        TIBIA_TALES_MAIN_SUCCESSOR,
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
        TIBIA_TALES_WITH_PHYSICAL_JOURNEYS,
        &[TIBIA_TALES_WITHOUT_ARITO_REFERRAL],
    ),
    (
        "oteryn:quest.tibia_tales",
        TIBIA_TALES_WITH_ARITO_ENTRANCE,
        &[TIBIA_TALES_WITHOUT_ARITO_REFERRAL],
    ),
    // The native crypt and parcel extensions preserve saves from 3e0991642.
    (
        "oteryn:quest.too_hot_to_handle_quest",
        hash(b"f61af94ff30ae403c700fe861ecc1282bd6eaeb5dd7e0bf9af0e596a0edd295d"),
        &[hash(
            b"c37288dbe48d92cf0b1ba0bb0a108d5690393d564beed3775be9b55583e0f2ae",
        )],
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
];

const BIGFOOT: &str = "oteryn:quest.bigfoot_s_burden_quest";
const BIGFOOT_DAILY_PIN: DefinitionHash =
    hash(b"df8620ae335fac321af2ba24877b93a4dd7ba4b410285246f243446e96d1baaf");
const DANGEROUS_DEPTHS: &str = "oteryn:quest.dangerous_depths_quest";
const DANGEROUS_DEPTHS_DAILY_PIN: DefinitionHash =
    hash(b"44415f9239f0ff9b90d2b9b99436c4bcd8a8b53c9dc12bcc00bf849d6d275863");
const BIGFOOT_CRYSTAL_PACKAGES: &str =
    "oteryn:quest-progress/bigfoot-daily/crystal-packages-opened";
const REGIONAL_HUNT_PIN: DefinitionHash =
    hash(b"8258efcb98b85612008651c44718c938f2f441eaaebd30ec4ce8883ee8de0f99");
const REGIONAL_HUNT_NPC_PIN: DefinitionHash =
    hash(b"34f99d4f5307560cceb0221e943d498ef2727242dcffbeef18fc22b5052b63f6");
const WRATH_PIN: DefinitionHash =
    hash(b"35444919ad3980650d3f18523963a8e843a7fbbd89d993cf8071a95303a3f177");
const WRATH_NPC_PIN: DefinitionHash =
    hash(b"589fe5d1018bdd7251f685421d079895615ac2f9b3db8426aafa90ad48fad457");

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

// Active definitions published by staging at 4699fb13f51a2083f3a05d741dda20b19dc465cc.
// These quests retain every existing track's initial value and range.
const Q115_STAGING_PREDECESSORS: &[(&str, DefinitionHash)] = &[
    (
        "oteryn:quest.adventures_of_galthen_quest",
        hash(b"610d37ee99a353c9a5cb00020f3d425e1e8fe72df4b585878968abfb559a6445"),
    ),
    (
        "oteryn:quest.authored.chakoya_iceberg_mini_world_change",
        hash(b"dcc9003ce8adaa91ab3c64f09d851ad985a939736cee59f41af9d89340d9c8e4"),
    ),
    (
        "oteryn:quest.authored.make_believe_quest",
        hash(b"2499cbae32c26b754dc40eaec5ba104f016ee2a51288bd47bf04b1fa91d9de1c"),
    ),
    (
        "oteryn:quest.blood_brothers_quest",
        hash(b"f4d3fe79cab0fccfc2e12c3cd1bfa9229d2f4dbc917179c37ab2243502a72414"),
    ),
    (
        "oteryn:quest.dangerous_depths_quest",
        hash(b"44415f9239f0ff9b90d2b9b99436c4bcd8a8b53c9dc12bcc00bf849d6d275863"),
    ),
    (
        "oteryn:quest.elemental_spheres_quest",
        hash(b"579cfac139a34bb36bcf7b100356310d8a5c08b7ce92a660c56d5986784fd9e4"),
    ),
    (
        "oteryn:quest.feaster_of_souls_quest",
        hash(b"8acd6fe89881104501808fa833169fcd09e67d205bb507260ace598c0760fdb5"),
    ),
    (
        "oteryn:quest.ferumbras_ascension_quest",
        hash(b"e612ad0f379b601b86b10d7c2b46d8e8ac7ce64c828cc12c5e4d686b9bf49620"),
    ),
    (
        "oteryn:quest.forgotten_knowledge_quest",
        hash(b"574ac9da5dbd660644de67c2c22bd2c21e4314612322b3b2c1c4e942878bbd3d"),
    ),
    (
        "oteryn:quest.formogar_mine_hoist",
        hash(b"17d1d5c6239e5a9b23e4fdaa6ee89231368e507ced80608c055b9f66ede55ebb"),
    ),
    (
        "oteryn:quest.giant_smithhammer_quest",
        hash(b"4242553063eec3ce16dd533c848c3f6a5cd716943b713c53a713ff42d8c80ce1"),
    ),
    (
        "oteryn:quest.goblin_merchant_quest",
        hash(b"52f34079861497c5687b92fc1b02cc48bfd5072af466ca308c112c946c25f81f"),
    ),
    (
        "oteryn:quest.grave_danger_quest",
        hash(b"d1cdf6655a94744e239e485b9051f8e7d073be20d228a64e2fd1e19eda40840a"),
    ),
    ("oteryn:quest.grimvale_quest", GRIMVALE_SHAMAN_TREASURE_PIN),
    (
        "oteryn:quest.heart_of_destruction_quest",
        hash(b"4d4d919cff9c211b7996f838cf149b5ce8ea2437509eb323b65eaf8535d3cb5f"),
    ),
    (
        "oteryn:quest.hero_of_rathleton_quest",
        hash(b"a124f146976b28bfedba9bf73d43e425fed9267ba60e7c23a523faba0bd11b38"),
    ),
    (
        "oteryn:quest.hidden_threats_quest",
        hash(b"0863383d44e7c74131f8d5424156f50df17a5ceb675eeb1be02218b288ebeadc"),
    ),
    (
        "oteryn:quest.hydra_egg_quest",
        hash(b"ae002be99d3196b93a23087bd929766e6160482da9fc3f36e054d91e5acc32e6"),
    ),
    (
        "oteryn:quest.liquid_black_quest",
        hash(b"bc7dbd9fe4c0b359e6bbcb328266a29851425af32446b0b7e7894e5f0fdd6156"),
    ),
    (
        "oteryn:quest.nightmare_outfits_quest",
        hash(b"63d6c648bcbc087f4277361c686926870b2df2c73d6570d3dd8ea13fbe7cabc1"),
    ),
    (
        "oteryn:quest.oramond_quest",
        hash(b"14add68a6b9dea227e09d5890b113dde1e4e0598b5020cea0a1614ca1bd34792"),
    ),
    (
        "oteryn:quest.outfit_and_addon_quests",
        hash(b"a9f70bb9fb2d498c4b82ff905d5b51dc774eb99e51d4701d651971dc15fb5831"),
    ),
    (
        "oteryn:quest.roshamuul_quest",
        hash(b"beb0238ab0c56f275b03946641b21b56013a8b8a5e0b189b77d785183ce7c1a9"),
    ),
    (
        "oteryn:quest.sea_of_light_quest",
        hash(b"53ce6affc98c8ae8f19d7ff2d05705e4bc5a29c07d8b62222a075ab757110e0a"),
    ),
    (
        "oteryn:quest.shadows_of_yalahar_quest",
        hash(b"8b00f0d3d2ce4ab414a0da26121b21557f14e876b7915261dbbfb63353b8269e"),
    ),
    (
        "oteryn:quest.spirithunters_quest",
        hash(b"0c53de87c15901141d802e755c207ef371181874793db6bc28a54c02b4d9711f"),
    ),
    (
        "oteryn:quest.the_gravedigger_of_drefia_quest",
        hash(b"35fe5d0a0cff3a0feee0c14d2d1c8a81bc1c86a3f676a450a33903202d0c7586"),
    ),
    (
        "oteryn:quest.the_inquisition_quest",
        hash(b"072963573a04f538f1746de44e9e5f812079490e7dfbaab32ada96ab9a5717d8"),
    ),
    (
        "oteryn:quest.the_isle_of_evil_quest",
        hash(b"573e29f8cffaaffbe4014ccef1b899159e09bfaa39fd2b6486f865c8072dff0d"),
    ),
    (
        "oteryn:quest.the_new_frontier_quest",
        hash(b"01379af8fd71e9cd2d6fcdc60ded0350a0e24dac00136fa09a5a736d8eab6963"),
    ),
    (
        "oteryn:quest.the_order_of_the_lion_quest",
        hash(b"963c2b3e439d3f176b70e315241876c310b64d28634c2a1335552a71007169dd"),
    ),
    (
        "oteryn:quest.the_secret_library_quest",
        hash(b"e5f4033817cca4c9f267379f185fa7c6ed2f2ec755544abc132221dc9b49b0a2"),
    ),
    (
        "oteryn:quest.threatened_dreams_quest",
        hash(b"270725e5daef3e43c211fc7f6061db2d4af2ccc1ed924bc942bf76240497e96a"),
    ),
    (
        "oteryn:quest.tibia_tales",
        hash(b"97df564833d439d17ea75888b3cafc53c7551b489aa52f58b2dc4640f8c38362"),
    ),
    (
        "oteryn:quest.troll_sabotage_quest",
        hash(b"d21062c47e89ef2ed8ce2a3a73c505a8e0e0beb710aeb3ed8d99af3d04f79d51"),
    ),
    (
        "oteryn:quest.what_a_foolish_quest",
        hash(b"3714b902a41c699da6cbb3daa3f9eb7b807047ca824c61ac9fca8e43a478e0b6"),
    ),
];

pub(super) fn retain_source_route_predecessors(catalogue: &mut QuestStateCatalogue) {
    for &(quest, saved) in SOURCE_ROUTE_PREDECESSORS
        .iter()
        .chain(Q115_STAGING_PREDECESSORS)
    {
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

const TIBIA_TALES_MAIN_SUCCESSOR: DefinitionHash =
    hash(b"8d57876f51450399a161496c4b34d1ab16ccf7f57b3102302774cd5f05585e45");

// The pkq2 Tibia Tales and Cursed Crystal source cohorts extend this successor.
const TIBIA_TALES_TRAIN_SUCCESSOR: DefinitionHash =
    hash(b"08ddd97de427afb52741eacdef7781de95f438f5a86a88915d484b447e885db7");
const TIBIA_TALES_WITHOUT_ARITO_REFERRAL: DefinitionHash =
    hash(b"3e47096ea96ec29008c3666724672aeea3489bcd8e02ce3131c5be0a2837f05f");
// Captured from the production loader after adding Spider Cult and Jack.
const TIBIA_TALES_WITH_PHYSICAL_JOURNEYS: DefinitionHash =
    hash(b"ee6d7df9c7235fce3f2b97df303fd9b53e1ed46dc6585a437c93df8acc2256d7");

// The production loader's Q115 definition adds one default-zero entrance track.
const TIBIA_TALES_WITH_ARITO_ENTRANCE: DefinitionHash =
    hash(b"7c8efa7c7c9a9e179c8d3f8690b8a41ce8b3ebc27b6365912f8384a04a9d8b8e");

const FORGOTTEN_KNOWLEDGE_PREMIUM: DefinitionHash =
    hash(b"574ac9da5dbd660644de67c2c22bd2c21e4314612322b3b2c1c4e942878bbd3d");

const TIBIA_TALES_WITH_LIONS_ROCK: DefinitionHash =
    hash(b"97df564833d439d17ea75888b3cafc53c7551b489aa52f58b2dc4640f8c38362");

// Exact successors captured from the integrated production loader. The unit
// hashes remain valid predecessors for their own quest.
const CONTENT_TRAIN_SUCCESSORS: &[(&str, DefinitionHash, DefinitionHash)] = &[
    // Exact composed q115 definitions retain the admitted unit predecessors.
    (
        "oteryn:quest.forgotten_knowledge_quest",
        hash(b"4c96930f43d73c762b1f0e546c0f71aa11a24a504fbde760e03327b4e0db74ce"),
        hash(b"a4a9cce3c356d9aa27b549d0242f31411ce31a960abd4770635e938bdc1b55ab"),
    ),
    (
        "oteryn:quest.forgotten_knowledge_quest",
        hash(b"cbc0d3c2dfe847aa97daad45f4d322331ea90416ed774d5dddfc4cc7b4567281"),
        hash(b"a4a9cce3c356d9aa27b549d0242f31411ce31a960abd4770635e938bdc1b55ab"),
    ),
    (
        "oteryn:quest.forgotten_knowledge_quest",
        hash(b"8e18724c1c487c209d08b109e7c969829502ef936d72b4f84aab58bd6f1f679a"),
        hash(b"a4a9cce3c356d9aa27b549d0242f31411ce31a960abd4770635e938bdc1b55ab"),
    ),
    (
        "oteryn:quest.formogar_mine_hoist",
        hash(b"17d1d5c6239e5a9b23e4fdaa6ee89231368e507ced80608c055b9f66ede55ebb"),
        hash(b"150b9479ea524f1cbfe97d86a41587b7ba825215cdbd30e5900a5ca8d9c5d552"),
    ),
    (
        "oteryn:quest.giant_smithhammer_quest",
        hash(b"02d322ad993f1194f9b16fab996570c08b8d23b29d85d1cc39c19f1473e5c3e4"),
        hash(b"b3be6781e4fb0c448884b6e0736fb8f45876d8a00a94aaadc5eec39dea13a294"),
    ),
    (
        "oteryn:quest.giant_smithhammer_quest",
        hash(b"50bcf5c02dbbbd3a4ac6326dcd43ea563fa96fc8b1ca5d9274d3aa989a04d215"),
        hash(b"b3be6781e4fb0c448884b6e0736fb8f45876d8a00a94aaadc5eec39dea13a294"),
    ),
    (
        "oteryn:quest.goblin_merchant_quest",
        hash(b"6a7abf586d279cd807c0ebd03967cab2116fc3bb036e72072a9ac1fccf81129b"),
        hash(b"d070e05f1a48b24244a50affa0b2cb6e2a83e77ac6e6b2feee289a1b74b24d4c"),
    ),
    (
        "oteryn:quest.goblin_merchant_quest",
        hash(b"75ed65085049b76c051ac4d92a8af8d59a3d015fa4cf1c0a973d0c5287f661f2"),
        hash(b"d070e05f1a48b24244a50affa0b2cb6e2a83e77ac6e6b2feee289a1b74b24d4c"),
    ),
    (
        "oteryn:quest.heart_of_destruction_quest",
        hash(b"4d4d919cff9c211b7996f838cf149b5ce8ea2437509eb323b65eaf8535d3cb5f"),
        hash(b"9748a1b1916b6daa1fc7b4c592fbe3b38d7ac147cc0562d5f3721449afd27582"),
    ),
    (
        "oteryn:quest.heart_of_destruction_quest",
        hash(b"faab6766a35836e4f9ee56374c2d111e262375ea8fbe03da6c6f531ac98e1bfa"),
        hash(b"9748a1b1916b6daa1fc7b4c592fbe3b38d7ac147cc0562d5f3721449afd27582"),
    ),
    (
        "oteryn:quest.hero_of_rathleton_quest",
        hash(b"a124f146976b28bfedba9bf73d43e425fed9267ba60e7c23a523faba0bd11b38"),
        hash(b"8dcf42e15ec22e0a91ba8e2aef6eb3ed4781b9696eba94addce090621378174f"),
    ),
    (
        "oteryn:quest.hidden_threats_quest",
        hash(b"0863383d44e7c74131f8d5424156f50df17a5ceb675eeb1be02218b288ebeadc"),
        hash(b"64ba750d23cbe52ae1b37f7f90e3798343a0028b5714c1787d986a059d6b627a"),
    ),
    (
        "oteryn:quest.outfit_and_addon_quests",
        hash(b"f9785be106728cc026d6515c8e092eb08965d3d8e65bcb3a54f0816041a4d9dc"),
        hash(b"f0b4cbc2acec82d985f26f7ce7da2cca5bd2cb2f28d6417fafef368a7b3d175d"),
    ),
    (
        "oteryn:quest.roshamuul_quest",
        hash(b"412c05125eccfa1d849ebc9ea6d95071fb14cb892c07707668d6c728f0b48177"),
        hash(b"b29e4c98fbb686e7d188d9476a378479fe639a0de1aed1a1a32e0aba287aef3c"),
    ),
    (
        "oteryn:quest.the_queen_of_the_banshees_quest",
        hash(b"32cdd6f504fc316133423cac07489eb9164f00ea9cd93e0c550eeb5efc66f488"),
        hash(b"63cba0e4ca19cd51b1619cd4a5e05d7148e7dc214eea2ba856005a36b4b8b928"),
    ),
    (
        "oteryn:quest.the_secret_library_quest",
        hash(b"a929c96c2d53600c966d585531e1ab3a674ab394740697b53fe30f884c0630d4"),
        hash(b"ba625d6cd4737b02c9a88de4a4e1aec1b047460318249793735322fe8c8ed2c6"),
    ),
    (
        "oteryn:quest.the_thieves_guild_quest",
        hash(b"33d25a33aa923a7ef18664d529e7dbfb87bef7a00a32cd696d5ffb4fefc5b616"),
        hash(b"a2e3b069b6005d6d045d784a662a7a48e30954355cc8d97af44f6b4f39926a5d"),
    ),
    (
        "oteryn:quest.tibia_tales",
        hash(b"3e47096ea96ec29008c3666724672aeea3489bcd8e02ce3131c5be0a2837f05f"),
        hash(b"e6575a9b58c06d622bf4f32e9dce8f67a91407b02ce83b221bd939458d270512"),
    ),
    (
        "oteryn:quest.tibia_tales",
        hash(b"4bc3fe57d6e18a10a467d3944a6cbebcf592554d1ac35c7722db35973ddedd92"),
        hash(b"e6575a9b58c06d622bf4f32e9dce8f67a91407b02ce83b221bd939458d270512"),
    ),
    (
        "oteryn:quest.tibia_tales",
        hash(b"7c8efa7c7c9a9e179c8d3f8690b8a41ce8b3ebc27b6365912f8384a04a9d8b8e"),
        hash(b"e6575a9b58c06d622bf4f32e9dce8f67a91407b02ce83b221bd939458d270512"),
    ),
    (
        "oteryn:quest.tibia_tales",
        hash(b"8d57876f51450399a161496c4b34d1ab16ccf7f57b3102302774cd5f05585e45"),
        hash(b"e6575a9b58c06d622bf4f32e9dce8f67a91407b02ce83b221bd939458d270512"),
    ),
    (
        "oteryn:quest.tibia_tales",
        hash(b"ee6d7df9c7235fce3f2b97df303fd9b53e1ed46dc6585a437c93df8acc2256d7"),
        hash(b"e6575a9b58c06d622bf4f32e9dce8f67a91407b02ce83b221bd939458d270512"),
    ),
    (
        "oteryn:quest.authored.chakoya_iceberg_mini_world_change",
        CHAKOYA_ICEBERG_PREDECESSORS.1,
        hash(b"44d0d22226d5e668428f3aebedd43aeb80f9f7ae12d59e026c29c00f7db33fa9"),
    ),
    (
        "oteryn:quest.demon_oak",
        hash(b"4a22d6fc365d36435dd7805abddc6c90fd88ac273cd39fb3d2f4aa98e5aa7201"),
        hash(b"92fd5c588ad988a33bcd5712874c665d5e8d35ee0c05aa5057223d2c4cddaf4a"),
    ),
    (
        "oteryn:quest.ferumbras_ascension_quest",
        hash(b"69a1b3cfaa0d7f3b921da0ea7bb3bafd1de62a22e484e4c333541ba29c9b2a79"),
        hash(b"f1c9dafd5f4fdb8692d429dd29e6a4bc5a58c141cba8e4edcd40b845c7d37f59"),
    ),
    (
        "oteryn:quest.forgotten_knowledge_quest",
        hash(b"cbc0d3c2dfe847aa97daad45f4d322331ea90416ed774d5dddfc4cc7b4567281"),
        hash(b"8e18724c1c487c209d08b109e7c969829502ef936d72b4f84aab58bd6f1f679a"),
    ),
    (
        "oteryn:quest.grave_danger_quest",
        hash(b"9f8957002452ecfe907a4be7430a5910db697ac88b74efe8dfaeab0dce568531"),
        hash(b"5a72d8226379792c85e600f598be36c5ef9f80f13942db1159d28b88f9922419"),
    ),
    (
        "oteryn:quest.grave_danger_quest",
        hash(b"d1cdf6655a94744e239e485b9051f8e7d073be20d228a64e2fd1e19eda40840a"),
        hash(b"5a72d8226379792c85e600f598be36c5ef9f80f13942db1159d28b88f9922419"),
    ),
    (
        "oteryn:quest.grimvale_quest",
        GRIMVALE_ANCIENT_FEUD,
        hash(b"6800b978859279b04c2e8a86b694ae3b49b6611f17a1131cf62b7614ca65094f"),
    ),
    (
        "oteryn:quest.grimvale_quest",
        GRIMVALE_INVESTIGATION_UNIT,
        hash(b"6800b978859279b04c2e8a86b694ae3b49b6611f17a1131cf62b7614ca65094f"),
    ),
    (
        "oteryn:quest.hero_of_rathleton_quest",
        hash(b"64adbc090f3a6fb5d23717f20df5a460637154420ef736f9c01d710d5f4a0867"),
        hash(b"8dcf42e15ec22e0a91ba8e2aef6eb3ed4781b9696eba94addce090621378174f"),
    ),
    (
        "oteryn:quest.hydra_egg_quest",
        hash(b"c2247451fc15ba29360c581a59805205a6b8d3a606392342f1c99660cfdea6fa"),
        hash(b"605ef93107240055cdbc3850fe790acb8a0dae4aa7176b3c0afdc469bc3bee0e"),
    ),
    (
        "oteryn:quest.grimvale_quest",
        GRIMVALE_ANCIENT_FEUD,
        hash(b"557c812404122582fbe088f7aa702be4045fdc4881e2082ed9449f1e8a6837aa"),
    ),
    (
        "oteryn:quest.grimvale_quest",
        GRIMVALE_INVESTIGATION_UNIT,
        hash(b"557c812404122582fbe088f7aa702be4045fdc4881e2082ed9449f1e8a6837aa"),
    ),
    (
        "oteryn:quest.hero_of_rathleton_quest",
        hash(b"64adbc090f3a6fb5d23717f20df5a460637154420ef736f9c01d710d5f4a0867"),
        hash(b"597bd6a906dd703151812e92e1654394ee04aafeb3c391de9ffdbcfce7fc696c"),
    ),
    (
        "oteryn:quest.oramond_quest",
        hash(b"2ce10b7b1e032998e034a19a1b352a487354a9d2f9a6c7fa4c546ac6fecfbb20"),
        hash(b"2a82d55a3b257281bddb21646f6edafef57a0db34bd367dbe872926b28ecdbc1"),
    ),
    (
        "oteryn:quest.forgotten_knowledge_quest",
        hash(b"cbc0d3c2dfe847aa97daad45f4d322331ea90416ed774d5dddfc4cc7b4567281"),
        FORGOTTEN_KNOWLEDGE_PREMIUM,
    ),
    (
        "oteryn:quest.hero_of_rathleton_quest",
        HERO_OF_RATHLETON_PRE_NPC,
        hash(b"a124f146976b28bfedba9bf73d43e425fed9267ba60e7c23a523faba0bd11b38"),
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
        "oteryn:quest.grave_danger_quest",
        hash(b"9f8957002452ecfe907a4be7430a5910db697ac88b74efe8dfaeab0dce568531"),
        hash(b"1c45adf9b31fceb05beebd7ece7bf2ff4d8dabfa8a761c1f025d6354b44e578e"),
    ),
    (
        "oteryn:quest.grimvale_quest",
        GRIMVALE_INVESTIGATION_UNIT,
        GRIMVALE_SHAMAN_TREASURE_PIN,
    ),
    (
        "oteryn:quest.grimvale_quest",
        GRIMVALE_INVESTIGATION_UNIT,
        GRIMVALE_ANCIENT_FEUD,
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
        hash(b"a9f70bb9fb2d498c4b82ff905d5b51dc774eb99e51d4701d651971dc15fb5831"),
    ),
    (
        "oteryn:quest.the_ape_city_quest",
        hash(b"3e8a82c701c48fb9e42db74edc6a0c3821b2f1e71dddf805b8d3553043dae44d"),
        hash(b"36a42b73db21b6e58303c3f613656d1c9d78f8bf741152d68dc14f9d71ecaa31"),
    ),
    (
        "oteryn:quest.the_inquisition_quest",
        hash(b"072963573a04f538f1746de44e9e5f812079490e7dfbaab32ada96ab9a5717d8"),
        hash(b"4a94af602928fe9581150b4d1ace34719a0f5ba5f2ec7518d98c4dcdaad7513a"),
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
    (
        "oteryn:quest.the_secret_library_quest",
        hash(b"22db0b0b39a6a299def5ea0466fd0def68f98d9ccba6e209ae2108ecefec0a6b"),
        hash(b"e5f4033817cca4c9f267379f185fa7c6ed2f2ec755544abc132221dc9b49b0a2"),
    ),
    (
        "oteryn:quest.tibia_tales",
        TIBIA_TALES_WITHOUT_ARITO_REFERRAL,
        TIBIA_TALES_WITH_LIONS_ROCK,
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
        "oteryn:quest.spike_task",
        hash(b"7b897e36d812c3d514522b6ab27fcbb2675797b7b90310147676d4802dc0ba76"),
        SPIKE_MERGED_PIN,
    ),
    (
        "oteryn:quest.hero_of_rathleton_quest",
        hash(b"a124f146976b28bfedba9bf73d43e425fed9267ba60e7c23a523faba0bd11b38"),
        hash(b"64adbc090f3a6fb5d23717f20df5a460637154420ef736f9c01d710d5f4a0867"),
    ),
    (
        "oteryn:quest.nightmare_outfits_quest",
        hash(b"dc94a505cae469502aacecb2886cf794f483a0a5082583c9c9fdf505f592bca2"),
        hash(b"03cb9086b70431c8864b610ad9cc5576067edd75052d0ec223ca76490dd9b283"),
    ),
    (
        "oteryn:quest.outfit_and_addon_quests",
        hash(b"f9785be106728cc026d6515c8e092eb08965d3d8e65bcb3a54f0816041a4d9dc"),
        hash(b"8cda89e00ef93db039243d2a73e122442a6d1f38a33e5519b49a1e2eccc328bc"),
    ),
    (
        "oteryn:quest.the_beginning_quest",
        hash(b"e7262552558e41f8213c5f4a8dd38f9b976f772606b06df3ba258b3fd545e0ec"),
        hash(b"b192b6a7b8470fcff0dd3385f370d569032e8a112d422493b316e83fd575af29"),
    ),
    (
        "oteryn:quest.the_new_frontier_quest",
        hash(b"61034f9e3365c8817d659f8ffa59a0f21e404d2a41dfc6099a48a5cedd71018f"),
        hash(b"3972a5350c7004e83ad325f3e690326746498fff5d92426d03d6760c028f641d"),
    ),
    (
        "oteryn:quest.the_new_frontier_quest",
        hash(b"6aba631a049bcb9213d7192bcc98fcaf7c94ef7ce643c4c741c7f738f3e0a233"),
        hash(b"3972a5350c7004e83ad325f3e690326746498fff5d92426d03d6760c028f641d"),
    ),
    (
        "oteryn:quest.the_new_frontier_quest",
        NEW_FRONTIER_AUTHORED_PIN,
        hash(b"3972a5350c7004e83ad325f3e690326746498fff5d92426d03d6760c028f641d"),
    ),
    (
        "oteryn:quest.heart_of_destruction_quest",
        hash(b"4d4d919cff9c211b7996f838cf149b5ce8ea2437509eb323b65eaf8535d3cb5f"),
        hash(b"faab6766a35836e4f9ee56374c2d111e262375ea8fbe03da6c6f531ac98e1bfa"),
    ),
    (
        "oteryn:quest.too_hot_to_handle_quest",
        hash(b"f61af94ff30ae403c700fe861ecc1282bd6eaeb5dd7e0bf9af0e596a0edd295d"),
        hash(b"c627413423f62a744b8e64eb1b46b4789b123683cb7247e3c1689157c0002be0"),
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
            && ((current != TIBIA_TALES_WITH_PHYSICAL_JOURNEYS
                && active == Some(TIBIA_TALES_WITH_ARITO_ENTRANCE))
                || (current != TIBIA_TALES_WITH_ARITO_ENTRANCE
                    && active == Some(TIBIA_TALES_WITH_PHYSICAL_JOURNEYS))
                || (current == TIBIA_TALES_MAIN_SUCCESSOR
                    && matches!(
                        active,
                        Some(TIBIA_TALES_WITHOUT_ARITO_REFERRAL | TIBIA_TALES_TRAIN_SUCCESSOR)
                    ))))
        || is_content_train_successor(quest, current, active)
}

// Canonical loader output for the stable Farmine topic and its prior routes.
const AUTHORED_GAMEPLAY_PREDECESSORS: &[(&str, DefinitionHash, &[DefinitionHash])] = &[
    (
        "oteryn:quest.ancient_aucar_outfits_quest",
        hash(b"4221aebf42da88e86fd6cc7d22a06d7f36c8fb1a1483bd0215207dd23aacd556"),
        &[hash(
            b"15af870df9b81d3059e7a8d44bd291d726f5ec7675c62e631252aa7d6d90dfdc",
        )],
    ),
    (
        "oteryn:quest.the_new_frontier_quest",
        NEW_FRONTIER_AUTHORED_PIN,
        &[
            hash(b"f419510de4813df96a8270dcd2f648101981daa98ef1fe46fade5dab4d636984"),
            hash(b"78161561d1fda5955ac5783020a521447d1924558bd69fad889b1bf8ba39a4d6"),
            hash(b"af6dcf481c46b3e06577bd6ba47cb37fa06aca9e37b48b21c36b6159b3b4d462"),
            hash(b"cb5d7d7008e10821fc65677dec2475d278235b7f5c82ac1f99a2e615873b9e1c"),
        ],
    ),
    (
        "oteryn:quest.forgotten_knowledge_quest",
        FORGOTTEN_KNOWLEDGE_PREMIUM,
        &[hash(
            b"7c8fb4db0fb8337f76845628b63801630f184e1f98105d1269b39adb9261015f",
        )],
    ),
    (
        "oteryn:quest.the_new_frontier_quest",
        NEW_FRONTIER_AUTHORED_PIN,
        &[
            hash(b"e781a83be954e7111b4aec158c5d0f17e101441b1c242380cd8d432f55d019ef"),
            hash(b"f419510de4813df96a8270dcd2f648101981daa98ef1fe46fade5dab4d636984"),
            hash(b"78161561d1fda5955ac5783020a521447d1924558bd69fad889b1bf8ba39a4d6"),
            hash(b"af6dcf481c46b3e06577bd6ba47cb37fa06aca9e37b48b21c36b6159b3b4d462"),
            hash(b"cb5d7d7008e10821fc65677dec2475d278235b7f5c82ac1f99a2e615873b9e1c"),
        ],
    ),
];

pub(super) fn published_hash(quest: &str, current: DefinitionHash) -> DefinitionHash {
    CITATION_REFRESHES
        .iter()
        .find(|(owner, refreshed, _)| *owner == quest && refreshed.contains(&current))
        .map_or(current, |(_, _, published)| *published)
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
        hash(b"a124f146976b28bfedba9bf73d43e425fed9267ba60e7c23a523faba0bd11b38"),
        hash(b"cab96523f101dda9dea22ea0b0c6b3a88054c5c5f71949e5f93f205fac1495f6"),
        hash(b"aec1fbb66d6cbb19a6d3d9fa5c3a51999d1f159c8d1cee8d427ad3075adea0a5"),
    ),
    (
        "oteryn:quest.tibia_tales",
        TIBIA_TALES_WITH_LIONS_ROCK,
        hash(b"26e770c01a6deddd293cde040494caabee10def864f616bac7e8afa01b7d5dde"),
        hash(b"52cc0637ab01ee36326fbbd0f9f89aa45579e78d280cfea01ca44481eb27d64c"),
    ),
];

fn retain_npc_snapshot_predecessors(catalogue: &mut QuestStateCatalogue) {
    for &(quest, active, saved, replacement) in NPC_SNAPSHOT_PREDECESSORS {
        if catalogue.definition_hash(quest) != Some(active) {
            continue;
        }
        let defaults = match quest {
            "oteryn:quest.grave_danger_quest" => catalogue
                .declared_tracks()
                .filter(|track| track.quest == quest)
                .map(|track| (track.key.clone(), track.initial))
                .collect(),
            "oteryn:quest.hero_of_rathleton_quest" => {
                let revised =
                    hash(b"ff35b12cadbb49906f18eb3bc278667569849055d3a1ae1ad753720b86fcd025");
                let Some(defaults) = super::npc_rules::legacy_defaults(catalogue, quest, &saved)
                    .or_else(|| super::npc_rules::legacy_defaults(catalogue, quest, &revised))
                else {
                    continue;
                };
                defaults.clone()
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

const TIBIA_TALES: &str = "oteryn:quest.tibia_tales";

// Reconstructed from the composed catalogue by removing Hidden Threats.
const TIBIA_TALES_BEFORE_HIDDEN_THREATS: DefinitionHash =
    hash(b"030a182c134eefa56aacc15534814526a9c0b2f5c22b27db8189b1bedc6b380a");

/// Reconstruct the published Tibia Tales definition by removing only q115's
/// additive tracks and callbacks. Accept it only if it matches the known pin.
fn before_hidden_threats(catalogue: &QuestStateCatalogue) -> Option<DefinitionHash> {
    let prefix = "oteryn:quest-callback/hidden-threats/";
    catalogue.transition("oteryn:quest-callback/hidden-threats/heat-first")?;
    let prior_track = |key: &str| {
        !key.strip_prefix("oteryn:quest-progress/quest/u11_50/hidden_threats/")
            .is_some_and(|suffix| {
                matches!(
                    suffix,
                    "forge_uses"
                        | "corym_works_door01"
                        | "corym_works_door02"
                        | "corym_works_door03"
                )
            })
    };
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
            .filter(|track| prior_track(&track.key))
            .collect(),
        transitions
            .into_iter()
            .filter(|transition| !transition.key.starts_with(prefix))
            .collect(),
    )
    .ok()?
    .definition_hash(TIBIA_TALES)?;
    matches!(
        previous,
        TIBIA_TALES_WITHOUT_ARITO_REFERRAL
            | TIBIA_TALES_WITH_ARITO_ENTRANCE
            | TIBIA_TALES_BEFORE_HIDDEN_THREATS
    )
    .then_some(previous)
}

pub(super) fn retain_predecessors(catalogue: &mut QuestStateCatalogue) {
    for &(quest, predecessor, active) in CONTENT_TRAIN_SUCCESSORS {
        if catalogue.definition_hash(quest) != Some(active) {
            continue;
        }
        let aliases = catalogue.predecessors.entry(quest.into()).or_default();
        if !aliases.iter().any(|entry| entry.hash == predecessor) {
            aliases.push(NpcDefinitionPredecessor {
                hash: predecessor,
                defaults: Default::default(),
            });
        }
    }
    let prior = before_hidden_threats(catalogue);
    let composed = prior == Some(TIBIA_TALES_BEFORE_HIDDEN_THREATS);
    retain(
        catalogue,
        GAMEPLAY_PREDECESSORS
            .iter()
            .chain([&NEW_FRONTIER_NATIVE_PREDECESSORS]),
        if composed {
            Some(TIBIA_TALES_WITH_PHYSICAL_JOURNEYS)
        } else {
            prior
        },
    );
    retain_npc_snapshot_predecessors(catalogue);
    if let Some(hash) = prior {
        retain_tibia_tales_pin(catalogue, hash);
        if composed {
            retain_tibia_tales_pin(catalogue, TIBIA_TALES_WITH_PHYSICAL_JOURNEYS);
            retain_tibia_tales_pin(catalogue, TIBIA_TALES_WITH_ARITO_ENTRANCE);
        }
    }
}

fn retain_tibia_tales_pin(catalogue: &mut QuestStateCatalogue, hash: DefinitionHash) {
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

pub(super) fn retain_authored_predecessors(catalogue: &mut QuestStateCatalogue) {
    retain(catalogue, AUTHORED_GAMEPLAY_PREDECESSORS, None);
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
        if is_successor(quest, current, active)
            || (quest == TIBIA_TALES
                && tibia_tales_prior.is_some_and(|prior| is_successor(quest, current, Some(prior))))
        {
            let unit_pin = is_content_train_successor(quest, current, active).then_some(current);
            let grave_defaults = previous.contains(&GRAVE_DANGER_PRE_ZELOS).then(|| {
                catalogue
                    .declared_tracks()
                    .filter(|track| track.quest == quest)
                    .map(|track| (track.key.clone(), track.initial))
                    .collect::<std::collections::BTreeMap<_, _>>()
            });
            let predecessors = catalogue.predecessors.entry(quest.into()).or_default();
            for hash in previous.iter().copied().chain(unit_pin) {
                let defaults = if hash == GRAVE_DANGER_PRE_ZELOS {
                    grave_defaults.clone().unwrap_or_default()
                } else {
                    Default::default()
                };
                if let Some(predecessor) = predecessors
                    .iter_mut()
                    .find(|predecessor| predecessor.hash == hash)
                {
                    if hash == GRAVE_DANGER_PRE_ZELOS {
                        predecessor.defaults = defaults;
                    }
                } else {
                    predecessors.push(NpcDefinitionPredecessor { hash, defaults });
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
            hash(b"7eeeb51a19ab487323a17ca610d6c4add87a0497a2ad0afe6f40c05cd22d1b73"),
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

/// Only the two admitted source transitions and their new clock were added.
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
        .filter(|(key, track)| track.quest == QUEST && key.as_str() != FOUNTAIN_CLOCK)
        .map(|(key, track)| (key.clone(), track.clone()))
        .collect();
    let transitions = catalogue
        .transitions
        .iter()
        .filter(|(key, transition)| {
            transition.quest == QUEST && !FOUNTAIN_TRANSITIONS.contains(&key.as_str())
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
    fn iceberg_raid_journey_allows_the_staging_survey_save() -> Result<(), String> {
        let state =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let (quest, current, previous) = CHAKOYA_ICEBERG_PREDECESSORS;
        assert_eq!(
            state.catalogue().definition_hash(quest),
            Some(hash(
                b"44d0d22226d5e668428f3aebedd43aeb80f9f7ae12d59e026c29c00f7db33fa9"
            ))
        );
        assert!(npc_rules::legacy_defaults(state.catalogue(), quest, &current).is_some());
        assert!(npc_rules::legacy_defaults(state.catalogue(), quest, &previous[0]).is_some());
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
            before_hidden_threats(&catalogue),
            Some(TIBIA_TALES_BEFORE_HIDDEN_THREATS)
        );
        for predecessor in [
            TIBIA_TALES_BEFORE_HIDDEN_THREATS,
            TIBIA_TALES_WITH_PHYSICAL_JOURNEYS,
            TIBIA_TALES_WITH_ARITO_ENTRANCE,
            TIBIA_TALES_WITHOUT_ARITO_REFERRAL,
        ] {
            assert!(npc_rules::legacy_defaults(&catalogue, quest, &predecessor).is_some());
        }
        assert!(npc_rules::legacy_defaults(&catalogue, quest, &main).is_some());
        for (successor, accepted) in [
            (TIBIA_TALES_TRAIN_SUCCESSOR, true),
            (TIBIA_TALES_WITHOUT_ARITO_REFERRAL, true),
            (TIBIA_TALES_WITH_LIONS_ROCK, true),
            (TIBIA_TALES_WITH_PHYSICAL_JOURNEYS, true),
            (TIBIA_TALES_WITH_ARITO_ENTRANCE, true),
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
                        | TIBIA_TALES_WITH_ARITO_ENTRANCE
                        | TIBIA_TALES_WITH_PHYSICAL_JOURNEYS
                )
            );
            assert_eq!(
                npc_rules::legacy_defaults(&catalogue, quest, &TIBIA_TALES_WITHOUT_ARITO_REFERRAL)
                    .is_some(),
                matches!(
                    successor,
                    TIBIA_TALES_WITH_ARITO_ENTRANCE | TIBIA_TALES_WITH_PHYSICAL_JOURNEYS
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
        assert_eq!(
            npc_rules::legacy_definition_hash(catalogue, quest),
            Some(HERO_OF_RATHLETON_PRE_NPC)
        );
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
            ("storage/24850", 0),
        ]
        .into_iter()
        .map(|(track, value)| (format!("oteryn:quest-progress/{track}"), value))
        .collect();
        assert_eq!(
            npc_rules::legacy_defaults(catalogue, quest, &HERO_OF_RATHLETON_PRE_NPC),
            Some(&expected)
        );
        Ok(())
    }

    #[test]
    fn source_routes_keep_exact_main_quest_pins() -> Result<(), String> {
        let loaded =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        for &(quest, saved) in SOURCE_ROUTE_PREDECESSORS
            .iter()
            .chain(Q115_STAGING_PREDECESSORS)
        {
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
            let active = catalogue.definition_hash(quest);
            assert!(is_successor(quest, current, active), "{quest}: {active:?}");
            let unit_pin = is_content_train_successor(quest, current, active).then_some(current);
            for pin in previous.iter().copied().chain(unit_pin) {
                let actual = npc_rules::legacy_defaults(catalogue, quest, &pin);
                let defaults = if pin == GRAVE_DANGER_PRE_ZELOS {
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
            assert_eq!(catalogue.definition_hash(quest), Some(active), "{quest}");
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
                "{quest}: {:?}",
                loaded.catalogue().definition_hash(quest)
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
fn troll_sabotage_accepts_staging_character_progress() -> Result<(), String> {
    let loaded = super::loader::load_embedded_quest_state("troll-sabotage-predecessor")
        .map_err(|error| format!("{error:?}"))?;
    let saved = hash(b"2f409e8112005dd200f7c6dcb80bbb77b756e32555b8acc0ce56f25c65d3bb7f");
    let defaults = super::npc_rules::legacy_defaults(
        loaded.catalogue(),
        "oteryn:quest.troll_sabotage_quest",
        &saved,
    )
    .ok_or("Troll Sabotage staging predecessor")?;
    assert!(defaults.is_empty());
    Ok(())
}
