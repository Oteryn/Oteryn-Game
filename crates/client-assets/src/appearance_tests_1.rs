#[cfg(test)]
mod tests {
    use super::*;

    fn shifted(x: u32, y: u32) -> AppearanceMsg {
        AppearanceMsg {
            id: Some(1),
            frame_group: vec![FrameGroupMsg {
                sprite_info: Some(SpriteInfoMsg {
                    sprite_id: vec![1],
                    ..SpriteInfoMsg::default()
                }),
                ..FrameGroupMsg::default()
            }],
            flags: Some(FlagsMsg {
                shift: Some(ShiftMsg {
                    x: Some(x),
                    y: Some(y),
                }),
                ..FlagsMsg::default()
            }),
        }
    }

    #[test]
    fn smart_click_flags_distinguish_use_look_and_walk() -> Result<(), Box<dyn std::error::Error>> {
        for (bytes, expected) in [(&[0x38,1][..], (true,false,false)), (&[0x68,1], (false,true,false)), (&[0x28,1],(true,false,true)), (&[][..],(false,false,false))] {
            let mut message = shifted(0,0);
            message.flags = Some(FlagsMsg::decode(bytes)?);
            let item = convert(1,message).ok_or("appearance")?;
            assert_eq!((item.usable,item.unpassable,item.container),expected);
        }
        Ok(())
    }

    #[test]
    fn outfit_movement_uses_the_typed_walking_group() -> Result<(), Box<dyn std::error::Error>> {
        let mut message = shifted(0, 0);
        let mut walking = message.frame_group[0].clone();
        walking.sprite_info.as_mut().ok_or("sprite info")?.sprite_id = vec![2];
        // Native fixed_frame_group = 1 (outfit-moving), protobuf tag 1.
        let mut encoded = vec![8, 1];
        encoded.extend(walking.encode_to_vec());
        message
            .frame_group
            .push(FrameGroupMsg::decode(encoded.as_slice())?);
        assert_eq!(
            convert(1, message.clone()).map(|a| a.sprite_ids),
            Some(vec![1])
        );
        assert_eq!(
            convert_movement(1, &message).map(|a| a.sprite_ids),
            Some(vec![2])
        );
        Ok(())
    }

    #[test]
    fn only_an_outfit_without_a_standing_animation_runs_by_the_clock()
    -> Result<(), Box<dyn std::error::Error>> {
        let animate_always = [0xe8, 0x01, 1];
        let mut message = shifted(0, 0);
        assert!(!clocked(&message));
        message.flags = Some(FlagsMsg::decode(&animate_always[..])?);
        assert!(clocked(&message));
        let info = message.frame_group[0].sprite_info.as_mut();
        info.ok_or("sprite info")?.animation = Some(AnimationMsg::default());
        assert!(!clocked(&message));
        Ok(())
    }

    #[test]
    fn odd_fixed_and_mean_phase_durations_keep_their_remainders() -> Result<(), &'static str> {
        for (low, high, expected) in [(75, 75, 75), (75, 77, 76), (u32::MAX, u32::MAX, 10_000)] {
            let mut message = shifted(0, 0);
            let info = message
                .frame_group
                .first_mut()
                .and_then(|group| group.sprite_info.as_mut())
                .ok_or("sprite info")?;
            info.sprite_id = vec![1, 2];
            info.animation = Some(AnimationMsg {
                sprite_phase: vec![
                    PhaseMsg {
                        duration_min: Some(low),
                        duration_max: Some(high)
                    };
                    2
                ],
                ..AnimationMsg::default()
            });
            let appearance = convert(9, message).ok_or("converted effect")?;
            assert_eq!(appearance.phase_ms, [expected, expected]);
            assert_eq!(appearance.phase_at(u64::from(expected - 1)), Some(0));
            assert_eq!(appearance.phase_at(u64::from(expected)), Some(1));
        }
        Ok(())
    }

    #[test]
    fn an_oversized_displacement_makes_the_entry_unusable() {
        let kept = convert(1, shifted(8, MAX_DISPLACEMENT_PX));
        assert_eq!(
            kept.map(|kept| (kept.displacement_x, kept.displacement_y)),
            Some((8, MAX_DISPLACEMENT_PX))
        );
        assert!(convert(1, shifted(u32::MAX, 0)).is_none());
        assert!(convert(1, shifted(0, MAX_DISPLACEMENT_PX + 1)).is_none());
    }

    fn with_flags(width: u32, flags: FlagsMsg) -> Option<Appearance> {
        let message = AppearanceMsg {
            id: Some(1),
            frame_group: vec![FrameGroupMsg {
                sprite_info: Some(SpriteInfoMsg {
                    pattern_width: Some(width),
                    sprite_id: vec![1; width as usize],
                    ..SpriteInfoMsg::default()
                }),
                ..FrameGroupMsg::default()
            }],
            flags: Some(flags),
        };
        convert(1, message)
    }

    #[test]
    fn a_hangable_entry_follows_the_hook_of_its_tile() {
        let hook = |direction| FlagsMsg {
            hook: Some(HookMsg {
                direction: Some(direction),
            }),
            ..FlagsMsg::default()
        };
        let hooks: Vec<_> = [hook(1), hook(2), hook(7)]
            .into_iter()
            .map(|flags| with_flags(1, flags).map(|wall| wall.hook))
            .collect();
        assert_eq!(
            hooks,
            [Some(Hook::South), Some(Hook::East), Some(Hook::None)]
        );

        let hanging = FlagsMsg {
            hang: Some(true),
            ..FlagsMsg::default()
        };
        let on = |width, hook, x| {
            with_flags(width, hanging.clone()).map(|item| {
                pattern(
                    &item,
                    Placement {
                        hook,
                        ..Placement::at(x, 5, 7)
                    },
                )
            })
        };
        assert_eq!(on(3, Hook::None, 1), Some((0, 0, 0)));
        assert_eq!(on(3, Hook::South, 1), Some((1, 0, 0)));
        assert_eq!(on(3, Hook::East, 1), Some((2, 0, 0)));
        assert_eq!(on(2, Hook::East, 1), Some((0, 0, 0)));
        assert_eq!(on(1, Hook::South, 0), Some((0, 0, 0)));
    }
}
