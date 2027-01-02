//! Compile-time inputs for public constants and match patterns. Serde cannot run in
//! const evaluation. Accept only ordered objects with the declared fields, unescaped
//! text, decimal integers and fixed arrays. Missing, repeated or extra fields fail
//! the build, including for mechanics which have no fallible startup hook.

pub(super) use oteryn_gameplay_domain::domain::const_json::ConstJson as Reader;

macro_rules! facts {
    (@read $r:ident, str) => { $r.nonempty_text() };
    (@read $r:ident, position) => {{
        $r.token(b'[');
        let x = facts!(@read $r, u16);
        $r.token(b',');
        let y = facts!(@read $r, u16);
        $r.token(b',');
        let floor = facts!(@read $r, i8);
        $r.token(b']');
        (x,y,floor)
    }};
    (@read $r:ident, [$kind:tt; $size:expr]) => {{
        $r.token(b'[');
        let mut values = [facts!(@read $r, $kind); $size];
        let mut i = 1;
        while i < $size {
            $r.token(b',');
            values[i] = facts!(@read $r, $kind);
            i += 1;
        }
        $r.token(b']');
        values
    }};
    (@read $r:ident, $kind:ident) => {{
        let number = $kind::from_str_radix($r.integer(), 10);
        match number { Ok(n) => n, Err(_) => unreachable!() }
    }};
    (@type str) => { &'static str };
    (@type position) => { (u16,u16,i8) };
    (@type [$kind:tt; $size:expr]) => { [facts!(@type $kind); $size] };
    (@type $kind:ident) => { $kind };
    ($file:literal, $($vis:vis $constant:ident: $kind:tt = $field:ident,)+) => {
        struct Facts {
            $($field: facts!(@type $kind),)+
        }
        const FACTS: Facts = {
            let mut reader = $crate::quest::mechanic_facts::Reader::new(include_str!($file));
            reader.token(b'{');
            reader.field("schema");
            reader.token(b'1');
            $(reader.token(b',');
              reader.field(stringify!($field));
              let $field = facts!(@read reader, $kind);)+
            reader.finish_object();
            Facts { $($field,)+ }
        };
        $($vis const $constant: facts!(@type $kind) = FACTS.$field;)+
    };
}
pub(super) use facts;

// Independent of the production inputs so assertions still detect a changed key.
#[cfg(test)]
pub(super) mod expected {
    facts!(
        "../../tests/fixtures/mechanic_expectations.json",
        pub(crate) PODZILLA_ROOTKRAKEN: str = podzilla_rootkraken,
        pub(crate) SPITE_FIRE: str = spite_fire,
        pub(crate) HIVE_NATIVE_KOLLOS_KILL: str = hive_native_kollos_kill,
        pub(crate) FIND_OLD_NASTY: str = find_old_nasty,
        pub(crate) START_DISREPAIR: str = start_disrepair,
        pub(crate) GRUMPY_STONE: str = grumpy_stone,
        pub(crate) TIRED_TREE: str = tired_tree,
        pub(crate) TOOTH_FAIRY: str = tooth_fairy,
        pub(crate) CHIEF_GRARKHAROK: str = chief_grarkharok,
        pub(crate) ALKESTIOS_START: str = alkestios_start,
        pub(crate) IKASSIS: str = ikassis,
        pub(crate) GHOSTLY_WOLF: str = ghostly_wolf,
        pub(crate) WOLF_PEACE: str = wolf_peace,
        pub(crate) A_SWAN: str = a_swan,
        pub(crate) MAELYRRA: str = maelyrra,
        pub(crate) MAELYRRA_START: str = maelyrra_start,
        pub(crate) ENFEEBLED_COUNT: str = enfeebled_count,
        pub(crate) FRAZZLEMAWS_COUNT: str = frazzlemaws_count,
        pub(crate) NIGHTMARE_INTRUDERS: str = nightmare_intruders,
        pub(crate) DREAMS_TRANSITION: str = dreams_transition,
        pub(crate) FAIRIES_COUNTER: str = fairies_counter,
        pub(crate) DARK_MOON_MIRROR: str = dark_moon_mirror,
        pub(crate) DANCING_FAIRY: str = dancing_fairy,
        pub(crate) UNLIKELY_COUPLE: str = unlikely_couple,
        pub(crate) KROAZUR_KILL: str = kroazur_kill,
    );
}

#[cfg(test)]
mod tests {
    use super::Reader;

    #[test]
    #[should_panic(expected = "unexpected JSON word")]
    fn rejects_duplicate_field_in_place_of_required_field() {
        let mut reader = Reader::new(r#"{"first":1,"first":2}"#);
        reader.token(b'{');
        reader.field("first");
        reader.integer();
        reader.token(b',');
        reader.field("other");
    }

    #[test]
    #[should_panic(expected = "unexpected JSON delimiter")]
    fn rejects_extra_field_after_last_expected_value() {
        let mut reader = Reader::new(r#"{"first":1,"extra":2}"#);
        reader.token(b'{');
        reader.field("first");
        reader.integer();
        reader.finish_object();
    }
}
