use std::num::NonZeroU32;

use serde::Serialize;
use silver_wolf_666_battle_core::{
    Battle, Command, LogMode, PreparedBattle, RobustVictorySearch, plan_robust_rotation,
};
use tauri::{AppHandle, Manager};

use crate::character_archive::CharacterArchive;
use crate::desktop_characters::with_active_archive_blocking;
#[cfg(test)]
use crate::enemy_formations::EnemyFormation;
#[cfg(test)]
use crate::official_simulation::waves_from_formation;
use crate::official_simulation::{
    CommandError, EnemySource, ResolvedEnemySlot, map_battle_error, prepare_encounter_waves,
    resolve_enemy_source,
};
use crate::workbench::{Name, PlannedFrame, PlannedReplay};

const SMART_PLAN_BUDGET: NonZeroU32 = NonZeroU32::new(240_000).unwrap();

#[derive(Serialize)]
pub(crate) struct OfficialPlanResult {
    pub result: RobustVictorySearch,
    pub names: Vec<Name>,
    pub replay: Option<PlannedReplay>,
}

fn build_planned_replay(
    plan: &PreparedBattle,
    commands: &[Command],
) -> Result<PlannedReplay, CommandError> {
    let mut battle = Battle::start(plan, LogMode::Detailed);
    let mut frames = Vec::with_capacity(commands.len() + 1);
    frames.push(PlannedFrame {
        snapshot: battle.snapshot(),
        event_count: battle.events().len(),
    });
    for command in commands {
        battle.apply(command).map_err(|error| CommandError {
            code: map_battle_error(&error),
        })?;
        frames.push(PlannedFrame {
            snapshot: battle.snapshot(),
            event_count: battle.events().len(),
        });
    }
    Ok(PlannedReplay {
        frames,
        events: battle.events().to_vec(),
    })
}

#[cfg(test)]
fn plan_encounter(
    archive: &CharacterArchive,
    team_id: &str,
    formation: &EnemyFormation,
) -> Result<OfficialPlanResult, CommandError> {
    plan_encounter_waves(
        archive,
        team_id,
        &waves_from_formation(formation),
        false,
        &[],
    )
}

fn plan_encounter_waves(
    archive: &CharacterArchive,
    team_id: &str,
    waves: &[Vec<ResolvedEnemySlot>],
    enable_techniques: bool,
    stage_buff_ids: &[u32],
) -> Result<OfficialPlanResult, CommandError> {
    let (plan, names) = prepare_encounter_waves(
        archive,
        team_id,
        waves,
        0,
        enable_techniques,
        stage_buff_ids,
    )?;
    let result = plan_robust_rotation(&plan, SMART_PLAN_BUDGET).map_err(|error| CommandError {
        code: map_battle_error(&error),
    })?;
    let replay = result
        .victory
        .as_ref()
        .map(|victory| {
            build_planned_replay(
                &plan.with_seed(result.representative_seed),
                &victory.commands,
            )
        })
        .transpose()?;
    Ok(OfficialPlanResult {
        result,
        names,
        replay,
    })
}

#[tauri::command]
pub(crate) async fn official_battle_plan(
    app: AppHandle,
    scope: Option<String>,
    team_id: String,
    enemy_source: EnemySource,
) -> Result<OfficialPlanResult, CommandError> {
    tauri::async_runtime::spawn_blocking(move || {
        let data_dir = app.path().app_local_data_dir().map_err(|_| CommandError {
            code: "storage_failed",
        })?;
        let enable_techniques = matches!(enemy_source, EnemySource::Preset { .. });
        let stage_buff_ids = enemy_source.stage_buff_ids().to_vec();
        let waves = resolve_enemy_source(&data_dir, &enemy_source)?;
        let mut planned = Err(CommandError {
            code: "storage_failed",
        });
        with_active_archive_blocking(&app, scope.as_deref(), |archive| {
            planned = plan_encounter_waves(
                archive,
                &team_id,
                &waves,
                enable_techniques,
                &stage_buff_ids,
            );
            Ok(())
        })
        .map_err(|error| CommandError { code: error.code })?;
        planned
    })
    .await
    .map_err(|_| CommandError {
        code: "storage_failed",
    })?
}

#[cfg(all(test, bundled_catalog))]
mod tests {
    use silver_wolf_666_battle_core::Outcome;

    use super::*;
    use crate::enemy_formations::Slot;
    use crate::workbench_tests::TestData;

    #[test]
    fn plans_official_encounter_with_replay_frames() {
        let dir = TestData::new();
        let mut archive = CharacterArchive::installed(dir.path()).unwrap();
        let saved = archive
            .save_team(
                None,
                "排轴测试队",
                &[
                    Some("character.1008".into()),
                    Some("character.1013".into()),
                    None,
                    None,
                ],
            )
            .unwrap();
        let formation = EnemyFormation {
            id: 1,
            name: "测试敌方".into(),
            slots: [
                Some(Slot {
                    enemy_id: "8001010".into(),
                    level: 60,
                }),
                None,
                None,
                None,
                None,
            ],
        };
        let planned = plan_encounter(&archive, &saved.id, &formation).unwrap();
        assert_eq!(planned.result.win_count, planned.result.sample_count);
        assert!(planned.result.mean_av_micros.is_some());
        let victory = planned.result.victory.expect("expected winning rotation");
        let replay = planned.replay.expect("expected planned replay");
        assert_eq!(replay.frames.len(), victory.commands.len() + 1);
        assert_eq!(
            replay.frames.last().unwrap().snapshot.outcome,
            Outcome::Victory
        );
        assert_eq!(
            replay.frames.last().unwrap().snapshot.av_micros,
            victory.av_micros
        );
    }
}
