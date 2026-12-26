//! Multi-seed robust DPR rotation planning and replay assembly for the desktop DPR calculator.

use std::{collections::BTreeMap, num::NonZeroU32};

use serde::Serialize;
use silver_wolf_666_battle_core::{
    Command, DprSearchOptions, OfficialCharacter, OfficialEquipment, PreparedBattle,
    STANDARD_DPR_SCENARIO, plan_robust_dpr_rotation_with_options,
};

use crate::{
    character_archive::{CharacterArchive, Error, TeamDprReadiness, TeamDprScenarioResult},
    workbench::build_planned_replay,
};

pub(crate) const DPR_PLAN_BUDGET: NonZeroU32 = NonZeroU32::new(48_000).unwrap();
pub(crate) const NEXT_GOLD_DPR_BUDGET: NonZeroU32 = NonZeroU32::new(24_000).unwrap();

pub(crate) struct DprScenarioSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub toughness: &'static [u16],
}

pub(crate) const DPR_SCENARIO_SPECS: [DprScenarioSpec; 3] = [
    DprScenarioSpec {
        id: "single",
        label: "单目标",
        toughness: &[120],
    },
    DprScenarioSpec {
        id: "three",
        label: "3目标",
        toughness: &[30, 120, 30],
    },
    DprScenarioSpec {
        id: "five",
        label: "5目标",
        toughness: &[30, 30, 120, 30, 30],
    },
];

#[derive(Clone, Serialize)]
pub struct DprScenarioSearch {
    pub evaluated: u32,
    pub budget: u32,
    pub sample_count: u32,
    pub mean_total_damage: u64,
    pub mean_dpr: f64,
    pub min_total_damage: u64,
    pub max_total_damage: u64,
    pub representative_seed: u32,
}

pub(crate) fn run_planned_dpr_scenario(
    characters: &[OfficialCharacter],
    equipment: &[OfficialEquipment],
    spec: &DprScenarioSpec,
    budget: NonZeroU32,
    max_threads: Option<usize>,
    seed_template: Option<&[Command]>,
) -> Result<TeamDprScenarioResult, Error> {
    let scenario = STANDARD_DPR_SCENARIO;
    let plan = PreparedBattle::official_dpr_with_equipment(characters, equipment, 0, 3)?;
    let planned = plan_robust_dpr_rotation_with_options(
        &plan,
        spec.toughness,
        scenario.cycles,
        DprSearchOptions {
            budget,
            max_threads,
            seed_template,
        },
    )?;
    let replay_plan = plan
        .with_dummies(spec.toughness)?
        .with_seed(planned.representative_seed);
    let replay = build_planned_replay(&replay_plan, &planned.commands)?;
    let search = DprScenarioSearch {
        evaluated: planned.evaluated,
        budget: planned.budget,
        sample_count: planned.sample_count,
        mean_total_damage: planned.mean_total_damage,
        mean_dpr: planned.mean_dpr,
        min_total_damage: planned.min_total_damage,
        max_total_damage: planned.max_total_damage,
        representative_seed: planned.representative_seed,
    };
    Ok(TeamDprScenarioResult {
        id: spec.id,
        label: spec.label,
        target_count: spec.toughness.len(),
        toughness: spec.toughness.to_vec(),
        result: planned.result,
        search: Some(search),
        commands: Some(planned.commands),
        replay: Some(replay),
    })
}

pub(crate) fn run_planned_dpr_scenarios(
    characters: &[OfficialCharacter],
    equipment: &[OfficialEquipment],
    budget: NonZeroU32,
    max_threads: Option<usize>,
    templates: Option<&BTreeMap<String, Vec<Command>>>,
) -> Result<Vec<TeamDprScenarioResult>, Error> {
    let mut results = Vec::with_capacity(DPR_SCENARIO_SPECS.len());
    for spec in &DPR_SCENARIO_SPECS {
        let hint = templates
            .and_then(|map| map.get(spec.id))
            .map(Vec::as_slice);
        results.push(run_planned_dpr_scenario(
            characters,
            equipment,
            spec,
            budget,
            max_threads,
            hint,
        )?);
    }
    Ok(results)
}

pub(crate) fn build_dpr_readiness_from_scenarios(
    unsupported_characters: Vec<String>,
    scenarios: Vec<TeamDprScenarioResult>,
) -> TeamDprReadiness {
    let three = scenarios.iter().find(|entry| entry.id == "three");
    let seed = three
        .and_then(|entry| entry.search.as_ref().map(|s| s.representative_seed))
        .unwrap_or(101);
    let result = three.map(|entry| entry.result.clone());
    TeamDprReadiness {
        seed,
        scenario: STANDARD_DPR_SCENARIO,
        unsupported_characters,
        result,
        scenarios,
    }
}

pub(crate) fn extract_templates(
    scenarios: &[TeamDprScenarioResult],
) -> BTreeMap<String, Vec<Command>> {
    scenarios
        .iter()
        .filter_map(|entry| {
            entry
                .commands
                .as_ref()
                .map(|cmds| (entry.id.to_owned(), cmds.clone()))
        })
        .collect()
}

impl CharacterArchive {
    #[cfg(test)]
    pub fn dpr_plan_with_budget(
        &self,
        team_id: &str,
        budget: NonZeroU32,
    ) -> Result<TeamDprReadiness, Error> {
        let resolved = self.official_team(team_id)?;
        if !resolved.unsupported_characters.is_empty() {
            return Ok(build_dpr_readiness_from_scenarios(
                resolved.unsupported_characters,
                Vec::new(),
            ));
        }
        let scenarios = run_planned_dpr_scenarios(
            &resolved.characters,
            &resolved.equipment,
            budget,
            None,
            None,
        )?;
        Ok(build_dpr_readiness_from_scenarios(Vec::new(), scenarios))
    }
}
