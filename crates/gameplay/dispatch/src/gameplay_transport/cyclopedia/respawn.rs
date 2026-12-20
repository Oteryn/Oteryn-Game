//! Resolve each canonical main area's durable selection before the native spawn loop.
use super::*;
impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn initialize_cyclopedia_respawn(
        &self,
    ) -> Result<(), ()> {
        let mut phase = "respawn_init";
        self.initialize_cyclopedia_respawn_progress(&mut phase)
            .await
    }

    pub(in crate::gameplay_transport) async fn initialize_cyclopedia_respawn_progress(
        &self,
        phase: &mut &'static str,
    ) -> Result<(), ()> {
        *phase = "respawn_init";
        // Other admitted map features do not imply qualified W12 content.
        if self.cyclopedia_content().is_none() {
            return Ok(());
        }
        let Some(map) = self.bundle_map() else {
            return Ok(());
        };
        let table = &map.overlay.base().subareas;
        if table.masks.is_empty() {
            return Ok(());
        }
        let Some(native) = self
            .active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay)
        else {
            return Err(());
        };
        *phase = "respawn_spell_lane";
        let permit = self.optional_spell_lane_permit().await.ok_or(())?;
        *phase = "respawn_runtime_binding";
        let binding = {
            let runtime = self.runtime.lock().await;
            runtime.owner_fence().map_err(|_| ())?;
            runtime.binding()
        };
        let legacy_area = content::legacy_area(table, map.entry_start).ok_or(())?;
        *phase = "respawn_durable_epoch";
        let improved = self
            .root
            .prepare_cyclopedia_epoch(
                self.character,
                self.holder,
                &permit,
                crate::durability::character_cyclopedia::CyclopediaWorldBinding {
                    scope: binding.runtime_scope(),
                    generation: binding.scope_generation().get(),
                    bundle: map.overlay.base().digest(),
                    epoch: self.reset_epoch,
                    main_areas: content::main_areas(table),
                    legacy_area,
                },
            )
            .await
            .map_err(|_| ())?;
        *phase = "respawn_apply";
        let mut runtime = self.runtime.lock().await;
        runtime.owner_fence().map_err(|_| ())?;
        let current = runtime.binding();
        if current.runtime_scope() != binding.runtime_scope()
            || current.scope_generation() != binding.scope_generation()
        {
            return Err(());
        }
        runtime
            .apply_cyclopedia_respawn(
                |cell| {
                    u16::try_from(cell.x)
                        .ok()
                        .zip(u16::try_from(cell.y).ok())
                        .zip(i8::try_from(-cell.floor).ok())
                        .and_then(|((x, y), floor)| table.resolve(x, y, floor))
                        .is_some_and(|(area, _)| improved.contains(&area))
                },
                |key| native.policies().cyclopedia_respawn_eligible(key),
            )
            .map_err(|_| ())?;
        Ok(())
    }
}
