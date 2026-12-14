-- A successful monster push transfers Ground custody, optionally merging a
-- conserved quantity into the destination stack. A failed push has no receipt.
CREATE TABLE game_monster_item_push_receipts (
    transaction_id uuid PRIMARY KEY CHECK (game_character_is_uuid_v7(transaction_id)),
    item_instance_id uuid NOT NULL REFERENCES game_item_instances(item_instance_id),
    actor_placement bytea NOT NULL CHECK (octet_length(actor_placement) = 16),
    position_revision numeric(20,0) NOT NULL CHECK (position_revision >= 0),
    step_due_us numeric(20,0) NOT NULL CHECK (step_due_us >= 0),
    holder_node_id uuid NOT NULL,
    holder_registration_revision numeric(20,0) NOT NULL,
    before_item jsonb NOT NULL,
    before_ground jsonb NOT NULL,
    destination bytea NOT NULL CHECK (octet_length(destination) = 10),
    receiver_id uuid REFERENCES game_item_instances(item_instance_id),
    before_receiver jsonb,
    before_receiver_ground jsonb,
    merge_quantity bigint NOT NULL CHECK (merge_quantity >= 0),
    stack_maximum integer,
    blocks_movement boolean NOT NULL,
    blocks_projectile boolean NOT NULL,
    immovable_block_solid boolean NOT NULL CHECK (NOT immovable_block_solid),
    created_xact_id xid8 NOT NULL DEFAULT pg_current_xact_id(),
    UNIQUE (actor_placement, position_revision, step_due_us, item_instance_id),
    CHECK ((receiver_id IS NULL AND before_receiver IS NULL AND before_receiver_ground IS NULL
            AND stack_maximum IS NULL AND merge_quantity = 0)
        OR (receiver_id IS NOT NULL AND receiver_id <> item_instance_id AND before_receiver IS NOT NULL
            AND before_receiver_ground IS NOT NULL AND stack_maximum IS NOT NULL AND merge_quantity > 0))
);
CREATE INDEX game_monster_item_push_by_item ON game_monster_item_push_receipts(item_instance_id);
CREATE INDEX game_monster_item_push_by_receiver ON game_monster_item_push_receipts(receiver_id);
REVOKE ALL ON game_monster_item_push_receipts FROM PUBLIC;
GRANT SELECT ON game_monster_item_push_receipts TO oteryn_game_runtime, oteryn_game_control;

-- Migration-owned projection of the pinned native item profiles. Runtime
-- callers may read it for planning but cannot supply or modify stack policy.
CREATE TABLE game_monster_item_push_stack_profiles (
    definition_family text NOT NULL CHECK (definition_family = 'Item'),
    definition_key text NOT NULL,
    definition_revision text NOT NULL,
    stack_maximum integer NOT NULL CHECK (stack_maximum BETWEEN 2 AND 65535),
    PRIMARY KEY (definition_family, definition_key, definition_revision)
);
REVOKE ALL ON game_monster_item_push_stack_profiles FROM PUBLIC;
GRANT SELECT ON game_monster_item_push_stack_profiles TO oteryn_game_runtime, oteryn_game_control;

-- BEGIN GENERATED MONSTER PUSH STACK PROFILES
-- Producer: tools/content-migration/monster_push_sql_admission.py --write
INSERT INTO game_monster_item_push_stack_profiles
SELECT 'Item', 'oteryn:item.tibia.i' || id, 'definition-r1', 100
FROM unnest(ARRAY[
    236, 237, 238, 239, 266, 268, 281, 282, 283, 284, 285, 643, 644, 647, 649, 675,
    676, 677, 678, 761, 762, 763, 774, 836, 841, 939, 940, 941, 943, 944, 945, 946,
    947, 948, 953, 954, 1781, 2878, 2892, 2894, 2992, 3010, 3017, 3020, 3023, 3024, 3026, 3027,
    3028, 3029, 3030, 3031, 3032, 3033, 3034, 3035, 3036, 3037, 3038, 3039, 3040, 3041, 3042, 3043,
    3044, 3058, 3060, 3061, 3062, 3068, 3076, 3077, 3078, 3104, 3105, 3106, 3107, 3108, 3109, 3110,
    3111, 3112, 3113, 3114, 3115, 3116, 3117, 3118, 3119, 3120, 3121, 3122, 3123, 3124, 3125, 3126,
    3127, 3128, 3129, 3130, 3131, 3135, 3136, 3137, 3138, 3139, 3140, 3141, 3142, 3143, 3144, 3147,
    3148, 3149, 3152, 3153, 3155, 3156, 3158, 3160, 3161, 3164, 3165, 3166, 3172, 3173, 3174, 3175,
    3176, 3177, 3178, 3179, 3180, 3182, 3188, 3189, 3190, 3191, 3192, 3195, 3197, 3198, 3200, 3202,
    3203, 3207, 3215, 3250, 3277, 3287, 3298, 3347, 3446, 3447, 3448, 3449, 3450, 3492, 3533, 3534,
    3577, 3578, 3579, 3580, 3581, 3582, 3583, 3584, 3585, 3586, 3587, 3588, 3589, 3590, 3591, 3592,
    3593, 3594, 3595, 3596, 3597, 3598, 3599, 3600, 3601, 3602, 3603, 3604, 3605, 3606, 3607, 3655,
    3658, 3659, 3660, 3661, 3668, 3673, 3674, 3723, 3724, 3725, 3726, 3727, 3728, 3729, 3730, 3731,
    3732, 3734, 3735, 3736, 3737, 3738, 3739, 3740, 3741, 4827, 4831, 4838, 4839, 4871, 5014, 5021,
    5096, 5466, 5479, 5678, 5804, 5808, 5809, 5875, 5876, 5877, 5878, 5879, 5880, 5881, 5882, 5883,
    5884, 5885, 5886, 5887, 5888, 5889, 5890, 5891, 5892, 5893, 5894, 5895, 5896, 5897, 5898, 5899,
    5900, 5901, 5902, 5904, 5905, 5906, 5909, 5910, 5911, 5912, 5913, 5914, 5919, 5920, 5921, 5922,
    5925, 5930, 5943, 5944, 5948, 5951, 5953, 5954, 6097, 6098, 6099, 6100, 6102, 6126, 6276, 6277,
    6278, 6279, 6392, 6393, 6499, 6500, 6526, 6528, 6534, 6535, 6536, 6537, 6539, 6540, 6541, 6542,
    6543, 6544, 6545, 6546, 6547, 6548, 6549, 6550, 6551, 6558, 6569, 6574, 7158, 7159, 7250, 7290,
    7363, 7364, 7365, 7366, 7367, 7368, 7372, 7373, 7374, 7375, 7376, 7377, 7378, 7439, 7440, 7443,
    7642, 7643, 7644, 7785, 7786, 7876, 7889, 8010, 8011, 8012, 8013, 8014, 8015, 8016, 8017, 8018,
    8019, 8020, 8031, 8143, 8177, 8192, 8194, 8195, 8196, 8197, 8199, 8775, 9016, 9027, 9028, 9053,
    9054, 9055, 9057, 9058, 9067, 9079, 9080, 9081, 9082, 9083, 9084, 9085, 9086, 9087, 9088, 9114,
    9233, 9251, 9537, 9613, 9615, 9631, 9632, 9633, 9634, 9635, 9636, 9637, 9638, 9639, 9640, 9641,
    9642, 9643, 9644, 9645, 9646, 9647, 9648, 9649, 9650, 9651, 9652, 9654, 9655, 9656, 9657, 9658,
    9659, 9660, 9661, 9662, 9663, 9664, 9665, 9666, 9667, 9668, 9683, 9684, 9685, 9686, 9688, 9689,
    9690, 9691, 9692, 9693, 9694, 10196, 10218, 10219, 10272, 10273, 10274, 10275, 10276, 10277, 10278, 10279,
    10280, 10281, 10282, 10283, 10289, 10291, 10292, 10293, 10295, 10296, 10297, 10298, 10299, 10300, 10301, 10302,
    10303, 10304, 10305, 10306, 10307, 10308, 10309, 10310, 10311, 10312, 10313, 10314, 10315, 10316, 10317, 10318,
    10319, 10320, 10321, 10328, 10329, 10341, 10342, 10343, 10344, 10345, 10397, 10404, 10405, 10407, 10408, 10409,
    10410, 10411, 10413, 10414, 10415, 10416, 10417, 10418, 10420, 10444, 10449, 10450, 10452, 10453, 10454, 10455,
    10456, 11443, 11444, 11445, 11446, 11447, 11448, 11449, 11450, 11451, 11452, 11453, 11454, 11455, 11456, 11457,
    11458, 11459, 11460, 11461, 11462, 11463, 11464, 11465, 11466, 11467, 11469, 11470, 11471, 11472, 11473, 11474,
    11475, 11476, 11477, 11478, 11479, 11480, 11481, 11482, 11483, 11484, 11485, 11486, 11487, 11488, 11489, 11490,
    11491, 11492, 11493, 11510, 11511, 11512, 11513, 11514, 11515, 11539, 11584, 11586, 11587, 11588, 11652, 11658,
    11659, 11660, 11661, 11666, 11671, 11672, 11673, 11680, 11681, 11682, 11683, 11684, 11685, 11702, 11703, 11982,
    12039, 12040, 12143, 12171, 12172, 12173, 12174, 12252, 12309, 12310, 12312, 12313, 12314, 12315, 12316, 12317,
    12517, 12541, 12544, 12545, 12551, 12552, 12553, 12554, 12555, 12556, 12557, 12600, 12601, 12730, 12742, 12802,
    12805, 12806, 13844, 13992, 14008, 14009, 14010, 14011, 14012, 14013, 14017, 14021, 14022, 14023, 14041, 14044,
    14052, 14053, 14054, 14076, 14077, 14078, 14079, 14080, 14081, 14082, 14083, 14084, 14085, 14112, 14142, 14143,
    14172, 14225, 14251, 14252, 14681, 14759, 15698, 15793, 16101, 16102, 16103, 16119, 16120, 16121, 16122, 16123,
    16124, 16125, 16126, 16127, 16128, 16129, 16130, 16131, 16132, 16133, 16134, 16135, 16136, 16137, 16138, 16139,
    16140, 16141, 16142, 16143, 16167, 16205, 16206, 16242, 16279, 17110, 17457, 17458, 17461, 17462, 17463, 17512,
    17668, 17809, 17817, 17818, 17819, 17820, 17821, 17822, 17823, 17826, 17827, 17830, 17831, 17847, 17848, 17849,
    17850, 17851, 17853, 17854, 17855, 17856, 17857, 18924, 18925, 18926, 18927, 18928, 18929, 18930, 18931, 18993,
    18994, 18995, 18996, 18997, 19082, 19083, 19084, 19085, 19110, 19111, 19146, 19219, 20029, 20030, 20047, 20062,
    20063, 20138, 20139, 20183, 20184, 20198, 20199, 20200, 20201, 20202, 20203, 20204, 20205, 20206, 20207, 20264,
    20276, 20310, 21089, 21103, 21143, 21144, 21145, 21146, 21158, 21182, 21193, 21194, 21195, 21196, 21197, 21198,
    21199, 21200, 21201, 21202, 21203, 21204, 21291, 21351, 21352, 21469, 21470, 21506, 21746, 21747, 21755, 21800,
    21801, 21814, 21816, 21819, 21820, 21837, 21954, 21974, 21975, 22007, 22043, 22046, 22050, 22051, 22052, 22053,
    22054, 22055, 22056, 22057, 22082, 22083, 22184, 22185, 22186, 22187, 22188, 22189, 22191, 22193, 22194, 22516,
    22656, 22693, 22720, 22721, 22722, 22723, 22724, 22728, 22729, 22730, 22737, 22870, 23373, 23374, 23375, 23487,
    23501, 23502, 23503, 23504, 23505, 23506, 23507, 23508, 23509, 23510, 23511, 23513, 23514, 23515, 23516, 23517,
    23518, 23519, 23520, 23521, 23522, 23523, 23524, 23535, 23536, 23545, 23986, 24380, 24381, 24382, 24383, 24384,
    24385, 24386, 24387, 24388, 24389, 24390, 24391, 24392, 24396, 24415, 24937, 24938, 24939, 24940, 24941, 24942,
    24948, 24961, 24962, 25089, 25244, 25360, 25361, 25689, 25691, 25692, 25693, 25694, 25695, 25696, 25697, 25701,
    25702, 25735, 25737, 25742, 25743, 25744, 25759, 26074, 27301, 27369, 27462, 27463, 27592, 27593, 27594, 27595,
    27596, 27597, 27598, 27599, 27600, 27601, 27602, 27603, 27604, 27606, 27607, 27608, 27618, 27619, 27620, 27621,
    27622, 27623, 27624, 27625, 27626, 27627, 27653, 27874, 28484, 28485, 28486, 28566, 28567, 28568, 28569, 28570,
    28821, 28822, 28823, 28824, 29345, 29346, 29347, 29408, 29409, 29410, 29411, 29412, 29413, 29414, 29415, 29416,
    29942, 29943, 29944, 29945, 29946, 30005, 30058, 30059, 30060, 30061, 30087, 30088, 30180, 30185, 30186, 30187,
    30188, 30189, 30190, 30191, 30192, 30193, 30198, 30202, 30208, 30268, 30269, 30270, 30271, 30277, 30282, 30284,
    30285, 30324, 30325, 30337, 30975, 31325, 31330, 31331, 31336, 31339, 31340, 31354, 31355, 31356, 31437, 31438,
    31439, 31440, 31441, 31442, 31443, 31558, 31559, 31560, 31561, 31588, 31589, 31590, 31591, 31592, 31593, 31594,
    31595, 31622, 31623, 31624, 31678, 31685, 31686, 31725, 31913, 31914, 32009, 32010, 32012, 32069, 32073, 32096,
    32197, 32227, 32228, 32567, 32578, 32579, 32580, 32583, 32593, 32594, 32595, 32596, 32597, 32598, 32599, 32600,
    32602, 32603, 32622, 32623, 32624, 32625, 32626, 32698, 32703, 32704, 32705, 32711, 32724, 32725, 32769, 32770,
    32771, 32772, 32773, 32774, 33778, 33779, 33780, 33781, 33920, 33921, 33922, 33923, 33924, 33925, 33926, 33927,
    33928, 33929, 33930, 33932, 33933, 33934, 33935, 33936, 33937, 33938, 33943, 33944, 33945, 33947, 33952, 33953,
    33982, 34008, 34014, 34018, 34019, 34020, 34021, 34022, 34023, 34024, 34025, 34077, 34100, 34101, 34102, 34103,
    34138, 34139, 34140, 34141, 34142, 34143, 34144, 34145, 34146, 34147, 34148, 34149, 34160, 34161, 34162, 34163,
    34164, 34237, 35563, 35571, 35572, 35573, 35574, 35578, 35579, 35580, 35581, 35588, 35596, 35610, 35611, 35612,
    35613, 35614, 35901, 35902, 36545, 36723, 36724, 36725, 36726, 36727, 36728, 36729, 36730, 36731, 36732, 36733,
    36734, 36735, 36736, 36737, 36738, 36739, 36740, 36741, 36742, 36769, 36770, 36771, 36772, 36773, 36774, 36775,
    36776, 36777, 36778, 36779, 36780, 36781, 36782, 36783, 36784, 36785, 36786, 36787, 36788, 36789, 36790, 36791,
    36792, 36793, 36794, 36795, 36796, 36805, 36806, 36807, 36808, 36809, 36820, 36821, 36822, 36823, 36835, 36838,
    36951, 36952, 36953, 36954, 36955, 36956, 36971, 36972, 37109, 37110, 37317, 37354, 37357, 37358, 37360, 37362,
    37364, 37366, 37374, 37375, 37376, 37377, 37378, 37379, 37380, 37382, 37390, 37391, 37392, 37393, 37394, 37395,
    37396, 37457, 37461, 37462, 37463, 37465, 37466, 37467, 37468, 37469, 37471, 37472, 37491, 37496, 37497, 37498,
    37499, 37500, 37501, 37502, 37503, 37504, 37505, 37506, 37507, 37508, 37509, 37510, 37511, 37512, 37513, 37514,
    37515, 37516, 37517, 37518, 37530, 37531, 37532, 37533, 37572, 37573, 37574, 37575, 37576, 37613, 37614, 37810,
    39036, 39037, 39038, 39039, 39040, 39132, 39375, 39376, 39377, 39378, 39379, 39380, 39381, 39382, 39383, 39384,
    39385, 39386, 39387, 39388, 39389, 39391, 39392, 39393, 39394, 39395, 39399, 39400, 39401, 39402, 39403, 39404,
    39405, 39406, 39407, 39408, 39409, 39410, 39411, 39412, 39413, 39414, 39415, 39416, 39417, 39418, 39543, 39669,
    39670, 39671, 39672, 39673, 39674, 39675, 39676, 39677, 39678, 39679, 39680, 39704, 39705, 39706, 39710, 40016,
    40527, 40528, 40529, 40530, 40531, 40532, 40533, 40534, 40535, 40582, 40583, 40584, 40585, 40586, 40587, 40603,
    43501, 43502, 43503, 43504, 43729, 43730, 43731, 43736, 43737, 43846, 43847, 43848, 43849, 43850, 43851, 43852,
    43853, 43854, 43855, 43856, 43857, 43858, 43859, 43961, 43962, 43963, 43964, 43965, 43966, 43967, 43968, 44438,
    44439, 44440, 44602, 44603, 44604, 44605, 44606, 44607, 44608, 44609, 44610, 44611, 44612, 44613, 44727, 44728,
    44729, 44736, 44737, 44738, 44739, 44740, 44741, 44742, 44743, 44744, 44745, 44746, 44747, 44748, 44749, 44750,
    44751, 44752, 46625, 46626, 47381, 47382, 47383, 47384, 47385, 47386, 47387, 47388, 47389, 47390, 47391, 47392,
    47393, 47394, 47395, 47396, 47397, 47398, 47399, 47400, 47401, 47402, 47403, 47404, 47405, 47406, 47407, 47408,
    47409, 47410, 47411, 47412, 47413, 47414, 47415, 47416, 47417, 47418, 47419, 47420, 47421, 47422, 47423, 47424,
    47425, 47426, 47427, 47428, 47429, 47430, 47431, 47432, 47433, 47434, 47435, 47436, 47437, 47438, 47439, 47440,
    47441, 47442, 47443, 47444, 47445, 47446, 47447, 47448, 47449, 47450, 47451, 47452, 47453, 47454, 47455, 47456,
    47457, 47458, 47459, 47460, 47461, 47462, 47463, 47465, 47466, 47467, 47468, 47470, 47471, 47472, 47473, 47474,
    47475, 47476, 47477, 47478, 47479, 47480, 47481, 47482, 47483, 47484, 47485, 47486, 47487, 47488, 47489, 47490,
    47491, 47492, 47493, 47494, 47495, 47496, 47497, 47498, 47499, 47500, 47501, 47502, 47503, 47504, 47505, 47506,
    47507, 47508, 47509, 47510, 47511, 47512, 47513, 47514, 47515, 47516, 47517, 47518, 47519, 47520, 47521, 47522,
    47523, 47524, 47525, 47526, 47527, 47528, 47529, 47530, 47531, 47532, 47533, 47534, 47535, 47536, 47537, 47538,
    47539, 47540, 47541, 47542, 47543, 47544, 47545, 47546, 47547, 47548, 47549, 47550, 47551, 47552, 47553, 47554,
    47555, 47556, 47557, 47558, 47559, 47560, 47561, 47562, 47563, 47564, 47565, 47566, 47567, 47568, 47569, 47570,
    47571, 47572, 47573, 47574, 47575, 47576, 47577, 47578, 47579, 47580, 47581, 47582, 47583, 47584, 47585, 47586,
    47587, 47588, 47589, 47590, 47591, 47592, 47593, 47594, 47595, 47596, 47598, 47600, 47601, 47602, 47603, 47604,
    47605, 47606, 47607, 47608, 47613, 47619, 47620, 47621, 47622, 47623, 47624, 47625, 47626, 47627, 47628, 47629,
    47631, 47632, 47633, 47634, 47635, 47636, 47637, 47638, 47639, 47640, 47641, 47642, 47643, 47644, 47645, 47646,
    47653, 47654, 47655, 47656, 47657, 47658, 47659, 47660, 47661, 47662, 47667, 47668, 47669, 47670, 47671, 47672,
    47673, 47674, 47675, 47676, 47677, 47678, 47679, 47680, 47681, 47682, 47683, 47684, 47685, 47686, 47687, 47688,
    47689, 47690, 47691, 47697, 47698, 47699, 47700, 47701, 47702, 47703, 47704, 47705, 47706, 47707, 47708, 47709,
    47710, 47711, 47712, 47713, 47714, 47715, 47716, 47717, 47718, 47719, 47722, 47723, 47724, 47725, 47726, 47727,
    47729, 47730, 47731, 47732, 47733, 47734, 47735, 47737, 47738, 47739, 47740, 47741, 47742, 47743, 47744, 47745,
    47746, 47747, 47748, 47749, 47750, 47751, 47752, 47753, 47754, 47755, 47756, 47757, 47758, 47759, 47760, 47761,
    47762, 47763, 47764, 47765, 47766, 47767, 47768, 47769, 47770, 47771, 47772, 47773, 47774, 47775, 47776, 47777,
    47778, 47779, 47780, 47781, 47783, 47784, 47786, 47787, 47788, 47789, 47790, 47791, 47792, 47793, 47794, 47795,
    47796, 47797, 47798, 47799, 47810, 47812, 47813, 47814, 47815, 47816, 47817, 47818, 47819, 47820, 47821, 47822,
    47823, 47824, 47825, 47826, 47827, 47828, 47829, 47830, 47831, 47832, 47838, 47839, 47840, 47842, 47844, 47845,
    47846, 47847, 47848, 47849, 47850, 47851, 47852, 47853, 47854, 47855, 47856, 47857, 47858, 47859, 47860, 47861,
    47862, 47863, 47864, 47865, 47866, 47867, 47868, 47869, 47870, 47871, 47872, 47873, 47874, 47875, 47876, 47877,
    47878, 47879, 47880, 47881, 47882, 47883, 47884, 47886, 47888, 47890, 47891, 47892, 47893, 47896, 47900, 47901,
    47902, 47903, 47904, 47905, 47906, 47907, 47908, 47909, 47910, 47911, 47913, 47914, 47915, 47916, 47917, 47918,
    47919, 47920, 47921, 47922, 47923, 47924, 47925, 47926, 47927, 47928, 47929, 47930, 47931, 47933, 47934, 47935,
    47936, 47937, 47938, 47939, 47940, 47941, 47942, 47943, 47944, 47945, 47946, 47947, 47948, 47949, 47950, 47951,
    47952, 47953, 47954, 47955, 47956, 47957, 47958, 47959, 47961, 47962, 47963, 47964, 47965, 47966, 47967, 47968,
    47969, 47973, 47974, 47975, 47976, 47977, 47978, 47979, 47980, 47981, 47984, 47985, 47986, 47987, 47988, 47989,
    47990, 47991, 47992, 47993, 47994, 47995, 47996, 47997, 47998, 47999, 48000, 48001, 48002, 48003, 48004, 48005,
    48006, 48032, 48033, 48034, 48035, 48036, 48037, 48038, 48039, 48040, 48041, 48042, 48043, 48044, 48045, 48046,
    48047, 48048, 48049, 48050, 48051, 48052, 48053, 48054, 48055, 48056, 48057, 48058, 48059, 48060, 48061, 48062,
    48063, 48064, 48065, 48066, 48067, 48068, 48069, 48070, 48071, 48072, 48073, 48074, 48075, 48076, 48077, 48078,
    48079, 48080, 48081, 48082, 48083, 48084, 48085, 48086, 48087, 48089, 48091, 48092, 48093, 48094, 48095, 48096,
    48097, 48098, 48099, 48116, 48249, 48250, 48251, 48252, 48253, 48254, 48255, 48256, 48273, 48508, 48509, 48510,
    48511, 48514, 48516, 48517, 48929, 48930, 48931, 48932, 48933, 48934, 48935, 48936, 48937, 48938, 48939, 48940,
    48941, 48942, 48943, 48944, 48945, 48946, 48947, 48948, 48949, 48950, 48951, 48952, 48953, 48954, 48955, 48956,
    48957, 48958, 48959, 48960, 48961, 48962, 48963, 48964, 48965, 48966, 48967, 48968, 48969, 48970, 48971, 48972,
    48973, 48974, 48975, 48976, 48977, 48978, 48979, 48980, 48981, 48982, 48983, 48984, 48985, 48986, 48987, 48988,
    48989, 48990, 48991, 48992, 48993, 48994, 48995, 48996, 48997, 48998, 48999, 49000, 49001, 49002, 49003, 49004,
    49005, 49006, 49007, 49008, 49009, 49010, 49011, 49012, 49013, 49014, 49015, 49016, 49017, 49018, 49019, 49020,
    49021, 49022, 49023, 49024, 49025, 49026, 49027, 49028, 49029, 49030, 49031, 49032, 49033, 49034, 49035, 49036,
    49037, 49038, 49039, 49040, 49041, 49073, 49074, 49075, 49076, 49077, 49078, 49079, 49080, 49081, 49082, 49084,
    49085, 49086, 49087, 49088, 49089, 49090, 49092, 49094, 49095, 49162, 49163, 49164, 49271, 49371, 49372, 49373,
    49891, 49892, 49893, 49894, 49908, 49909, 50054, 50055, 50056, 50057, 50058, 50059, 50060, 50061, 50063, 50064,
    50065, 50066, 50067, 50101, 50103, 50104, 50105, 50106, 50107, 50108, 50330, 50334, 51259, 51276, 51419, 51420,
    51421, 51422, 51423, 51424, 51425, 51426, 51427, 51428, 51429, 51430, 51443, 51444, 51445, 51446, 51447, 51448,
    51449, 51450, 51451, 51452, 51453, 51454, 51455, 51456, 51457, 51458, 51459, 51460, 51461, 51462, 51463, 51464,
    51465, 51466, 51467, 51471, 51472, 51473, 51474, 51475, 51476, 51477, 51478, 51479, 51480, 51482, 51484, 51485,
    51510, 51527, 51588, 51589, 51641, 51642, 51643, 51644, 51645, 51646, 51647, 51648, 51649, 51650, 51651, 51652,
    51653, 51654, 51721, 51724, 51725, 51726, 51727, 51728, 51729, 51730, 51731, 51732, 51733, 51734, 51735, 51736,
    51737, 51738, 51739, 51740, 51741, 51742, 51743, 51744, 51745, 51746, 51747, 52358, 52359, 52360, 52361, 52589,
    52632, 52633, 52635, 52636, 52662, 52663, 52664, 52705, 52706, 52707, 52710, 52711, 52712, 52713, 52714, 52715,
    52716, 52717, 52718, 52719, 52720, 52726, 52727, 52728, 52729, 52743, 52758, 52788, 52800, 52801, 52802, 52807,
    52808, 52809, 52810, 52811, 52812, 52813, 52814, 52815, 52864, 52865, 52866, 53002, 53003, 53004, 53005, 53162,
    53163, 53164, 53167, 53695, 53751, 53752, 53753, 53754, 53755, 53756, 53757, 53758, 53759, 53760, 53761, 53762,
    53763, 53764, 53765, 53766, 53767, 53768, 53769, 53770, 53771, 53772, 53773, 53774, 53778, 54128, 54266, 54268,
    54269, 54270, 54355, 54356, 54357, 54358, 54359, 54360, 54361, 54362, 54363, 54364, 54480, 54587, 54588, 54589,
    54590, 54591, 54592, 54593, 54594, 54595, 54596, 54597, 54598, 54599, 54600, 54601, 54602, 54603, 54604, 54630,
    54631, 54632, 54639, 54640
]) AS native(id);
-- END GENERATED MONSTER PUSH STACK PROFILES

CREATE FUNCTION game_monster_item_push_scope_current(
    g game_item_ground_locations, node uuid, registration numeric, expected_generation numeric
) RETURNS boolean LANGUAGE plpgsql VOLATILE AS $$
DECLARE
    suffix bytea := uuid_send(g.world_id) || uuid_send(COALESCE(g.channel_id, g.instance_id));
BEGIN
    IF expected_generation IS NULL
       OR g.runtime_scope_ownership_generation IS DISTINCT FROM expected_generation
       OR NOT game_runtime_scope_assignment_history_valid() THEN RETURN false; END IF;
    PERFORM 1
      FROM game_runtime_scope_assignments a
      JOIN game_durability_admission_runtime_guards guard
        ON guard.scope_key = CASE g.scope_kind WHEN 1 THEN '\x01'::bytea ELSE '\x02'::bytea END || suffix
     WHERE a.scope_key = CASE g.scope_kind WHEN 1 THEN '\x01'::bytea ELSE '\x03'::bytea END || suffix
       AND a.scope_kind = CASE g.scope_kind WHEN 1 THEN 1 ELSE 3 END
       AND a.world_id = g.world_id AND a.channel_id IS NOT DISTINCT FROM g.channel_id
       AND a.activity_instance_id IS NOT DISTINCT FROM g.instance_id AND a.house_key IS NULL
       AND a.state = 1 AND guard.ready AND guard.ownership_generation = expected_generation
       AND a.ownership_generation = expected_generation
       AND a.holder_node_id = node AND a.holder_registration_revision = registration
       FOR SHARE OF a, guard;
    RETURN FOUND AND game_node_lock_current_registration(node, registration);
END $$;

CREATE FUNCTION game_monster_item_push_attributes(p_item uuid) RETURNS jsonb
LANGUAGE sql STABLE AS $$
    SELECT COALESCE((
        SELECT m.source_attributes FROM game_native_map_item_receipts m
        JOIN game_item_instances i ON i.minted_transaction_id = m.transaction_id
        WHERE i.item_instance_id = p_item AND m.item_instance_id = p_item
    ), '{}'::jsonb)
$$;

CREATE FUNCTION game_monster_item_push_movable(p_item uuid) RETURNS boolean
LANGUAGE sql STABLE AS $$
    SELECT NOT (attrs ? '5') AND (attrs -> '4') IS DISTINCT FROM '100'::jsonb
    FROM game_monster_item_push_attributes(p_item) AS source(attrs)
$$;

CREATE FUNCTION game_monster_item_push_admit() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    i game_item_instances%ROWTYPE;
    g game_item_ground_locations%ROWTYPE;
BEGIN
    SELECT * INTO STRICT g FROM game_item_ground_locations WHERE item_instance_id = NEW.item_instance_id;
    IF NOT game_monster_item_push_scope_current(
        g, NEW.holder_node_id, NEW.holder_registration_revision,
        (NEW.before_ground->>'runtime_scope_ownership_generation')::numeric
    ) THEN
        RAISE EXCEPTION 'monster push requires current scope assignment and incarnation' USING ERRCODE = '23514';
    END IF;
    SELECT * INTO STRICT i FROM game_item_instances WHERE item_instance_id = NEW.item_instance_id FOR UPDATE;
    IF NEW.receiver_id IS NOT NULL AND NOT EXISTS (
        SELECT 1 FROM game_monster_item_push_stack_profiles
         WHERE (definition_family, definition_key, definition_revision, stack_maximum)
             = (i.definition_family, i.definition_production_key, i.definition_revision_ref, NEW.stack_maximum)
    ) THEN
        RAISE EXCEPTION 'monster push requires matching destination stack' USING ERRCODE = '23514';
    END IF;
    IF NEW.created_xact_id <> pg_current_xact_id() OR i.lifecycle <> 1
       OR to_jsonb(i) IS DISTINCT FROM NEW.before_item OR to_jsonb(g) IS DISTINCT FROM NEW.before_ground
       OR NOT game_monster_item_push_movable(NEW.item_instance_id)
       OR octet_length(g.spatial_position) <> 10 OR NEW.immovable_block_solid
       OR substring(NEW.destination from 9) <> substring(g.spatial_position from 9)
       OR abs(('x'||encode(substring(NEW.destination from 1 for 4),'hex'))::bit(32)::int::bigint
            - ('x'||encode(substring(g.spatial_position from 1 for 4),'hex'))::bit(32)::int::bigint)
        + abs(('x'||encode(substring(NEW.destination from 5 for 4),'hex'))::bit(32)::int::bigint
            - ('x'||encode(substring(g.spatial_position from 5 for 4),'hex'))::bit(32)::int::bigint) <> 1
       THEN
        RAISE EXCEPTION 'monster push requires unchanged adjacent Ground custody' USING ERRCODE = '23514';
    END IF;
    RETURN NEW;
END $$;

-- The runtime can only create a receipt via this owner-authenticated writer.
-- The incarnation secret is a bound input and is never stored in the receipt.
CREATE FUNCTION game_monster_item_push_open(
    p_scope bytea, p_node uuid, p_registration numeric, p_secret bytea,
    p_actor bytea, p_revision numeric, p_due numeric,
    p_item uuid, p_item_revision numeric, p_ordinal bigint,
    p_cells bytea[], p_maps text[], p_destination_xy bytea,
    p_receiver uuid, p_receiver_revision numeric, p_maximum integer, p_flags boolean[], p_generation numeric
) RETURNS SETOF game_monster_item_push_receipts
LANGUAGE plpgsql VOLATILE SECURITY DEFINER AS $$
DECLARE
    i game_item_instances%ROWTYPE;
    g game_item_ground_locations%ROWTYPE;
    receiver game_item_instances%ROWTYPE;
    receiver_ground game_item_ground_locations%ROWTYPE;
    dest bytea;
    maximum integer;
    merged bigint := 0;
BEGIN
    SELECT * INTO g FROM game_item_ground_locations WHERE item_instance_id = p_item;
    IF NOT FOUND OR p_scope IS DISTINCT FROM
            (CASE g.scope_kind WHEN 1 THEN '\x01'::bytea ELSE '\x03'::bytea END
             || uuid_send(g.world_id) || uuid_send(COALESCE(g.channel_id, g.instance_id)))
       OR NOT game_monster_item_push_scope_current(g, p_node, p_registration, p_generation)
       OR game_node_prove_current_incarnation(p_node, p_registration, p_secret) IS DISTINCT FROM true THEN
        RAISE EXCEPTION 'monster push requires current scope assignment and incarnation' USING ERRCODE = '23514';
    END IF;
    IF EXISTS (SELECT 1 FROM game_monster_item_push_receipts r
               WHERE r.actor_placement = p_actor AND r.position_revision = p_revision
                 AND r.step_due_us = p_due AND r.created_xact_id <> pg_current_xact_id()) THEN
        RAISE EXCEPTION 'monster push step already committed' USING ERRCODE = '23514';
    END IF;
    SELECT * INTO i FROM game_item_instances WHERE item_instance_id = p_item FOR UPDATE;
    IF NOT FOUND OR i.state_revision IS DISTINCT FROM p_item_revision OR i.lifecycle <> 1
       OR g.stack_ordinal IS DISTINCT FROM p_ordinal
       OR NOT EXISTS (SELECT 1 FROM unnest(p_cells, p_maps) target(cell, map)
                       WHERE (target.cell,target.map) = (g.spatial_position,g.map_revision)) THEN
        RAISE EXCEPTION 'monster push source changed' USING ERRCODE = '23514';
    END IF;
    dest := p_destination_xy || substring(g.spatial_position from 9);
    IF p_receiver IS NOT NULL THEN
        SELECT stack_maximum INTO maximum FROM game_monster_item_push_stack_profiles
         WHERE (definition_family, definition_key, definition_revision)
             = (i.definition_family, i.definition_production_key, i.definition_revision_ref);
        IF maximum IS NULL OR p_maximum IS DISTINCT FROM maximum THEN
            RAISE EXCEPTION 'monster push requires matching destination stack' USING ERRCODE = '23514';
        END IF;
        SELECT * INTO STRICT receiver FROM game_item_instances WHERE item_instance_id = p_receiver FOR UPDATE;
        SELECT * INTO STRICT receiver_ground FROM game_item_ground_locations WHERE item_instance_id = p_receiver;
        IF receiver.lifecycle <> 1 OR receiver.state_revision IS DISTINCT FROM p_receiver_revision
           OR receiver_ground.world_id <> g.world_id OR receiver_ground.scope_kind <> g.scope_kind
           OR receiver_ground.channel_id IS DISTINCT FROM g.channel_id
           OR receiver_ground.instance_id IS DISTINCT FROM g.instance_id
           OR receiver_ground.runtime_scope_ownership_generation <> g.runtime_scope_ownership_generation
           OR receiver_ground.spatial_position <> dest OR receiver_ground.map_revision <> g.map_revision
           OR (receiver.definition_family,receiver.definition_production_key,receiver.definition_revision_ref)
               IS DISTINCT FROM (i.definition_family,i.definition_production_key,i.definition_revision_ref)
           OR NOT game_monster_item_push_movable(p_receiver)
           OR (game_monster_item_push_attributes(p_receiver) - '15')
               IS DISTINCT FROM (game_monster_item_push_attributes(p_item) - '15')
           OR i.quantity > maximum OR receiver.quantity >= maximum
           OR EXISTS (SELECT 1 FROM game_item_nested_entries WHERE parent_item_instance_id IN (p_item,p_receiver))
           OR EXISTS (SELECT 1 FROM game_item_corpse_container_entries WHERE parent_item_instance_id IN (p_item,p_receiver))
           THEN
            RAISE EXCEPTION 'monster push requires matching destination stack' USING ERRCODE = '23514';
        END IF;
        merged := LEAST(i.quantity, maximum - receiver.quantity);
    ELSIF p_maximum IS NOT NULL THEN
        RAISE EXCEPTION 'monster push requires matching destination stack' USING ERRCODE = '23514';
    END IF;
    RETURN QUERY INSERT INTO game_monster_item_push_receipts (
        transaction_id,item_instance_id,actor_placement,position_revision,step_due_us,
        holder_node_id,holder_registration_revision,before_item,before_ground,destination,
        receiver_id,before_receiver,before_receiver_ground,merge_quantity,stack_maximum,
        blocks_movement,blocks_projectile,immovable_block_solid
    ) VALUES (
        game_character_uuid_v7(),p_item,p_actor,p_revision,p_due,p_node,p_registration,to_jsonb(i),to_jsonb(g),dest,
        p_receiver,CASE WHEN p_receiver IS NOT NULL THEN to_jsonb(receiver) END,
        CASE WHEN p_receiver IS NOT NULL THEN to_jsonb(receiver_ground) END,merged,maximum,
        p_flags[1],p_flags[2],p_flags[3]
    ) RETURNING *;
END $$;

CREATE FUNCTION game_monster_item_push_successor(r game_monster_item_push_receipts, p_item uuid) RETURNS boolean
LANGUAGE sql STABLE AS $$
    SELECT r.created_xact_id = pg_current_xact_id() AND EXISTS (
        SELECT 1 FROM game_item_instances i JOIN game_item_transfer_quantity_evidence e USING(item_instance_id)
        LEFT JOIN game_item_ground_locations g USING(item_instance_id)
        CROSS JOIN LATERAL (
            SELECT CASE WHEN p_item = r.item_instance_id THEN r.before_item ELSE r.before_receiver END AS item,
                   CASE WHEN p_item = r.item_instance_id THEN -r.merge_quantity ELSE r.merge_quantity END AS delta
        ) old
        CROSS JOIN LATERAL (SELECT (old.item->>'quantity')::bigint + old.delta AS quantity) successor
        WHERE p_item IN (r.item_instance_id,r.receiver_id)
          AND i.item_instance_id = p_item AND i.last_transaction_id = r.transaction_id
          AND e.transaction_id = r.transaction_id AND e.quantity_before = (old.item->>'quantity')::bigint
          AND i.state_revision = (old.item->>'state_revision')::numeric + 1
          AND (to_jsonb(i) - ARRAY['state_revision','last_transaction_id','quantity','lifecycle'])
              = (old.item - ARRAY['state_revision','last_transaction_id','quantity','lifecycle'])
          AND i.quantity = successor.quantity
          AND CASE
              WHEN p_item = r.receiver_id THEN i.lifecycle = 1 AND to_jsonb(g) = r.before_receiver_ground
              WHEN successor.quantity = 0 THEN i.lifecycle = 2 AND r.receiver_id IS NOT NULL AND g.item_instance_id IS NULL
              ELSE i.lifecycle = 1 AND g.spatial_position = r.destination
                AND (to_jsonb(g) - ARRAY['spatial_position','stack_ordinal'])
                    = (r.before_ground - ARRAY['spatial_position','stack_ordinal'])
              END
    )
$$;

CREATE FUNCTION game_monster_item_push_proven(r game_monster_item_push_receipts) RETURNS boolean
LANGUAGE sql STABLE AS $$
    SELECT game_monster_item_push_successor(r, r.item_instance_id)
       AND (r.receiver_id IS NULL OR game_monster_item_push_successor(r, r.receiver_id))
$$;

CREATE FUNCTION game_monster_item_push_receipt_proven() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF NOT game_monster_item_push_proven(NEW) THEN
        RAISE EXCEPTION 'monster push requires exact custody and conserved quantity' USING ERRCODE = '23514';
    END IF;
    RETURN NULL;
END $$;

CREATE FUNCTION game_monster_item_push_ground_current(p_item uuid) RETURNS boolean
LANGUAGE sql STABLE AS $$
    SELECT EXISTS (
        SELECT 1 FROM game_item_instances i
        JOIN game_item_ground_locations g USING(item_instance_id)
        JOIN game_monster_item_push_receipts r ON r.transaction_id = i.last_transaction_id
          AND i.item_instance_id IN (r.item_instance_id,r.receiver_id)
        CROSS JOIN LATERAL (SELECT CASE WHEN i.item_instance_id = r.item_instance_id
                                       THEN r.before_ground ELSE r.before_receiver_ground END AS ground) old
        WHERE i.item_instance_id = p_item AND i.lifecycle = 1 AND g.spatial_position = r.destination
          AND (to_jsonb(g) - ARRAY['spatial_position','stack_ordinal','runtime_scope_ownership_generation'])
              = (old.ground - ARRAY['spatial_position','stack_ordinal','runtime_scope_ownership_generation'])
          AND (g.runtime_scope_ownership_generation = (old.ground->>'runtime_scope_ownership_generation')::numeric
              OR EXISTS (SELECT 1 FROM game_native_map_scope_adoptions ad
                  WHERE ad.source_transaction_id=i.minted_transaction_id
                    AND ad.ownership_generation=g.runtime_scope_ownership_generation))
    )
$$;

CREATE TRIGGER game_monster_item_push_admit BEFORE INSERT ON game_monster_item_push_receipts
    FOR EACH ROW EXECUTE FUNCTION game_monster_item_push_admit();
CREATE CONSTRAINT TRIGGER game_monster_item_push_receipt_proven AFTER INSERT ON game_monster_item_push_receipts
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION game_monster_item_push_receipt_proven();
CREATE TRIGGER game_monster_item_push_immutable BEFORE UPDATE OR DELETE ON game_monster_item_push_receipts
    FOR EACH ROW EXECUTE FUNCTION game_item_immutable();
CREATE TRIGGER game_monster_item_push_no_truncate BEFORE TRUNCATE ON game_monster_item_push_receipts
    FOR EACH STATEMENT EXECUTE FUNCTION game_item_reject_truncate();

DO $push$
DECLARE edit record; body text; begin_at integer; signature text;
BEGIN
    FOR edit IN SELECT * FROM (VALUES
      ('game_item_instance_change_proven()', $arm$
        IF EXISTS (SELECT 1 FROM game_monster_item_push_receipts r
            WHERE r.transaction_id = NEW.last_transaction_id AND NEW.item_instance_id IN (r.item_instance_id,r.receiver_id)
              AND game_monster_item_push_proven(r)) THEN RETURN NULL; END IF;
      $arm$),
      ('game_item_ground_removal_proven()', $arm$
        IF EXISTS (SELECT 1 FROM game_monster_item_push_receipts r
            WHERE r.item_instance_id = OLD.item_instance_id AND r.before_ground = to_jsonb(OLD)
              AND game_monster_item_push_proven(r)) THEN RETURN NULL; END IF;
      $arm$),
      ('game_item_ground_insertion_guard()', $arm$
        IF EXISTS (SELECT 1 FROM game_monster_item_push_receipts r
            WHERE r.item_instance_id = NEW.item_instance_id AND r.destination = NEW.spatial_position
              AND (to_jsonb(NEW) - ARRAY['spatial_position','stack_ordinal'])
                  = (r.before_ground - ARRAY['spatial_position','stack_ordinal'])
              AND game_monster_item_push_proven(r)) THEN RETURN NULL; END IF;
      $arm$)
    ) AS chain(fn, arm) LOOP
        body := pg_get_functiondef(edit.fn::regprocedure);
        begin_at := regexp_instr(body, '\mBEGIN\M', 1, 1, 0, 'i');
        IF begin_at = 0 THEN RAISE EXCEPTION 'missing monster push guard %', edit.fn; END IF;
        EXECUTE overlay(body placing E'BEGIN\n'||edit.arm from begin_at for 5);
    END LOOP;
    FOREACH signature IN ARRAY ARRAY[
      'game_monster_item_push_open(bytea,uuid,numeric,bytea,bytea,numeric,numeric,uuid,numeric,bigint,bytea[],text[],bytea,uuid,numeric,integer,boolean[],numeric)',
      'game_monster_item_push_scope_current(game_item_ground_locations,uuid,numeric,numeric)',
      'game_monster_item_push_admit()', 'game_monster_item_push_receipt_proven()',
      'game_monster_item_push_attributes(uuid)', 'game_monster_item_push_movable(uuid)',
      'game_monster_item_push_successor(game_monster_item_push_receipts,uuid)',
      'game_monster_item_push_proven(game_monster_item_push_receipts)', 'game_monster_item_push_ground_current(uuid)'
    ] LOOP
        EXECUTE format('ALTER FUNCTION %s SET search_path=pg_catalog,%I,pg_temp',signature,current_schema());
        EXECUTE format('REVOKE ALL ON FUNCTION %s FROM PUBLIC',signature);
        EXECUTE format('GRANT EXECUTE ON FUNCTION %s TO oteryn_game_runtime',signature);
    END LOOP;
END $push$;
