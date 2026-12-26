use std::collections::BTreeSet;

use silver_wolf_666_battle_core::{
    Action, Battle, Command, EventKind, LogMode, OfficialCharacter, Outcome, PreparedBattle,
    supports_official_dpr_variant,
};
use silver_wolf_666_profiles::{Catalog, FrozenCharacter};

const EXTRA_SKILL_ALLOWLIST: [&str; 3] = [
    "character.1015", // Archer
    "character.1408", // Phainon
    "character.1508", // Rin Tohsaka
];

const EXTRA_ULT_ALLOWLIST: [&str; 3] = [
    "character.1302",          // Argenti
    "character.1415",          // Cyrene
    "trailblazer.destruction", // Destruction Trailblazer
];

const MAX_DECISIONS: usize = 28;

fn load_catalog() -> Catalog {
    Catalog::from_json(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../.m03-data/4.7.0/catalog.json"
    )))
    .expect("bundled catalog")
}

fn build_e6_character(catalog: &Catalog, form_id: &str, variant_id: &str) -> OfficialCharacter {
    let mut loadout = catalog
        .default_loadout_at(form_id, variant_id, 80, 6)
        .unwrap_or_else(|err| panic!("default loadout for {form_id}/{variant_id}: {err}"));
    loadout.config.eidolon = 6;
    let member = FrozenCharacter {
        character_form_id: form_id.into(),
        loadout,
    };
    catalog
        .dpr_character(&member)
        .unwrap_or_else(|err| panic!("resolve {form_id}/{variant_id}: {err}"))
        .unwrap_or_else(|| panic!("{form_id}/{variant_id} should resolve for official DPR"))
}

fn companion_ids(form_id: &str) -> &'static [&'static str] {
    match form_id {
        "character.1306" => &["character.1003"],
        "character.1415" => &["trailblazer.remembrance", "character.1306"],
        _ => &["character.1306"],
    }
}

fn choose_command(
    form_id: &str,
    decision_step: usize,
    legal: &[Command],
    enhanced_flags: &[bool],
) -> Command {
    if let Some(cmd) = legal
        .iter()
        .find(|cmd| cmd.action == Action::EnhancedUltimate)
    {
        return cmd.clone();
    }
    if let Some(cmd) = legal
        .iter()
        .find(|cmd| cmd.action == Action::EnhancedSkill && cmd.actor_id == form_id)
    {
        return cmd.clone();
    }
    if let Some(cmd) = legal
        .iter()
        .find(|cmd| cmd.action == Action::Ultimate && cmd.actor_id != "character.1302")
    {
        return cmd.clone();
    }
    let actor_cmds: Vec<_> = legal
        .iter()
        .zip(enhanced_flags.iter().copied())
        .filter(|(cmd, _)| cmd.actor_id != "character.1302" || cmd.action != Action::Ultimate)
        .collect();
    if let Some((cmd, _)) = actor_cmds
        .iter()
        .find(|(cmd, _)| cmd.actor_id == "character.1508" && cmd.action == Action::Basic)
    {
        return (*cmd).clone();
    }
    if let Some((cmd, _)) = actor_cmds.iter().find(|(cmd, enhanced)| {
        cmd.actor_id == "character.1408" && *enhanced && cmd.action == Action::Basic
    }) {
        return (*cmd).clone();
    }
    let target_preferred = if decision_step % 4 == 3 {
        Action::Basic
    } else {
        Action::Skill
    };
    if let Some((cmd, _)) = actor_cmds
        .iter()
        .find(|(cmd, _)| cmd.action == target_preferred)
    {
        return (*cmd).clone();
    }
    if let Some((cmd, _)) = actor_cmds
        .iter()
        .find(|(cmd, _)| cmd.action == Action::Skill || cmd.action == Action::Basic)
    {
        return (*cmd).clone();
    }
    legal[0].clone()
}

fn check_decision_window(
    battle: &Battle<'_>,
    label: &str,
    observed_extra_skill: &mut BTreeSet<String>,
    observed_extra_ult: &mut BTreeSet<String>,
    observed_enhanced_forms: &mut BTreeSet<String>,
) -> Vec<bool> {
    let duplicates = battle.duplicate_legal_ability_actions();
    assert!(
        duplicates.is_empty(),
        "{label}: duplicate legal ability actions: {duplicates:?}"
    );

    let legal = battle.legal_actions();
    let enhanced_flags: Vec<bool> = legal
        .iter()
        .map(|cmd| battle.is_enhanced_command(cmd))
        .collect();

    let mut seen = Vec::<(String, Action)>::new();
    for (cmd, expected_enhanced) in legal.iter().zip(enhanced_flags.iter().copied()) {
        if cmd.action == Action::EnhancedSkill {
            assert!(
                EXTRA_SKILL_ALLOWLIST.contains(&cmd.actor_id.as_str()),
                "{label}: unexpected EnhancedSkill for {}",
                cmd.actor_id
            );
            observed_extra_skill.insert(cmd.actor_id.clone());
        }
        if cmd.action == Action::EnhancedUltimate {
            assert!(
                EXTRA_ULT_ALLOWLIST.contains(&cmd.actor_id.as_str()),
                "{label}: unexpected EnhancedUltimate for {}",
                cmd.actor_id
            );
            observed_extra_ult.insert(cmd.actor_id.clone());
        }
        let key = (cmd.actor_id.clone(), cmd.action);
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        let mut cloned = battle.clone();
        let before = cloned.events().len();
        cloned
            .apply(cmd)
            .unwrap_or_else(|err| panic!("{label}: apply {cmd:?} failed: {err}"));
        let first_event = cloned.events()[before..].iter().find(|event| {
            event.source_id.as_deref() == Some(cmd.actor_id.as_str())
                && matches!(
                    event.kind,
                    EventKind::Action(action) | EventKind::EnhancedAction(action)
                        if action == cmd.action
                )
        });
        let Some(event) = first_event else {
            let allow_prepare_return = matches!(
                (cmd.actor_id.as_str(), cmd.action),
                ("character.1213" | "character.1501", Action::Skill)
            );
            assert!(
                allow_prepare_return,
                "{label}: missing Action/EnhancedAction event for {cmd:?}"
            );
            continue;
        };
        let actual_enhanced = matches!(event.kind, EventKind::EnhancedAction(_));
        assert_eq!(
            actual_enhanced, expected_enhanced,
            "{label}: enhanced mismatch for {cmd:?} (event={:?})",
            event.kind
        );
        if actual_enhanced {
            observed_enhanced_forms.insert(cmd.actor_id.clone());
        }
    }
    enhanced_flags
}

#[test]
fn all_characters_satisfy_action_contract_invariants() {
    let catalog = load_catalog();
    let mut variants = Vec::new();
    for (form_id, character) in &catalog.characters {
        for variant_id in character.variants.keys() {
            if supports_official_dpr_variant(form_id, variant_id) {
                variants.push((form_id.clone(), variant_id.clone()));
            }
        }
    }
    assert!(
        variants.len() >= 100,
        "expected full official variant roster, got {}",
        variants.len()
    );

    let mut observed_extra_skill = BTreeSet::new();
    let mut observed_extra_ult = BTreeSet::new();
    let mut observed_enhanced_forms = BTreeSet::new();

    for (form_id, variant_id) in &variants {
        let label = format!("{form_id}/{variant_id}");
        let mut team = vec![build_e6_character(&catalog, form_id, variant_id)];
        for companion_id in companion_ids(form_id) {
            team.push(build_e6_character(&catalog, companion_id, "base"));
        }
        let plan = PreparedBattle::official_dpr(&team, 42, 5)
            .unwrap_or_else(|err| panic!("{label}: setup failed: {err}"));
        let mut battle = Battle::start(&plan, LogMode::Detailed);
        for step in 0..MAX_DECISIONS {
            if battle.outcome() != Outcome::Ongoing {
                break;
            }
            let legal = battle.legal_actions();
            if legal.is_empty() {
                break;
            }
            let enhanced_flags = check_decision_window(
                &battle,
                &label,
                &mut observed_extra_skill,
                &mut observed_extra_ult,
                &mut observed_enhanced_forms,
            );
            let cmd = choose_command(form_id, step, &legal, &enhanced_flags);
            battle
                .apply(&cmd)
                .unwrap_or_else(|err| panic!("{label} step {step}: apply {cmd:?} failed: {err}"));
        }
    }

    let expected_extra_skill: BTreeSet<String> = EXTRA_SKILL_ALLOWLIST
        .into_iter()
        .map(str::to_owned)
        .collect();
    let expected_extra_ult: BTreeSet<String> =
        EXTRA_ULT_ALLOWLIST.into_iter().map(str::to_owned).collect();
    assert_eq!(
        observed_extra_skill, expected_extra_skill,
        "missing EnhancedSkill coverage"
    );
    assert_eq!(
        observed_extra_ult, expected_extra_ult,
        "missing EnhancedUltimate coverage"
    );
    assert!(
        observed_enhanced_forms.len() >= 15,
        "expected >= 15 enhanced-action forms observed, got {}: {observed_enhanced_forms:?}",
        observed_enhanced_forms.len()
    );
}
