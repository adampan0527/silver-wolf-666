/**
 * @vitest-environment happy-dom
 * Component tests for multi-seed DPR rotation search summary and lazy replay expansion.
 */
import { cleanup, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, test, vi } from 'vitest';
import { DprResults } from '../src/training/Dpr';
import type {
  CharacterSummary,
  Command,
  DprResult,
  PlannedReplay,
} from '../src/training/client';

vi.mock('../src/characters/CharacterCard', () => ({
  CharacterPortrait: () => <span />,
}));

afterEach(cleanup);

const mockProfile: CharacterSummary = {
  id: 'character.1310',
  name: '流萤',
  element: 'Fire',
  path: 'Destruction',
  source_ids: ['1310'],
  stats: {
    hp: null,
    attack: null,
    defense: null,
    speed: null,
    crit_rate: null,
    crit_damage: null,
    element_damage: null,
    break_effect: null,
    elation: null,
    healing_boost: null,
    energy_regeneration: null,
    effect_hit_rate: null,
    effect_resistance: null,
  },
};

describe('DprResults rotation search summary and replay', () => {
  test('renders multi-seed search summary and lazily expands planned replay', async () => {
    const user = userEvent.setup();
    const result: DprResult = {
      cycles: 3,
      total_damage: 3000,
      dpr: 1000,
      characters: [
        {
          unit_id: 'character.1310',
          own_damage: 3000,
          assist_damage: 0,
          dpr: 1000,
        },
      ],
      targets: [{ max_toughness: 120, damage: 3000, hits: [] }],
    };
    const commands: Command[] = [
      {
        decision_index: 0,
        actor_id: 'character.1310',
        action: 'skill',
        target_id: 'dpr:1',
      },
    ];
    const snapshot = {
      outcome: 'ongoing' as const,
      av_micros: 0,
      wave_index: 0,
      decision_index: 0,
      ordinary_actor_id: 'character.1310',
      skill_points: 3,
      skill_point_cap: 5,
      random_draws: 0,
      enemy_hp_lost: 0,
      units: [
        {
          unit_id: 'character.1310',
          is_ally: true,
          hp: 3000,
          max_hp: 3000,
          energy_milli: 120_000,
          max_energy_milli: 240_000,
          toughness: 0,
          max_toughness: 0,
          speed_micros: 150_000_000,
        },
        {
          unit_id: 'dpr:1',
          is_ally: false,
          hp: 100_000,
          max_hp: 100_000,
          energy_milli: 0,
          max_energy_milli: 0,
          toughness: 120,
          max_toughness: 120,
          speed_micros: 100_000_000,
        },
      ],
    };
    const replay: PlannedReplay = {
      frames: [
        { snapshot, event_count: 0 },
        { snapshot: { ...snapshot, av_micros: 10_000_000 }, event_count: 0 },
      ],
      events: [],
    };
    render(
      <DprResults
        result={result}
        search={{
          evaluated: 1200,
          budget: 48000,
          sample_count: 5,
          mean_total_damage: 3300,
          mean_dpr: 1100,
          min_total_damage: 3000,
          max_total_damage: 3600,
          representative_seed: 303,
        }}
        commands={commands}
        replay={replay}
        profiles={[mockProfile]}
        replayKey="team.1:single"
        unitName={(id) => (id === 'character.1310' ? '流萤' : id)}
      />,
    );

    expect(screen.getByText('5 局稳健搜索')).toBeTruthy();
    expect(screen.getByText(/代表局 #303/)).toBeTruthy();
    expect(screen.queryByRole('region', { name: '方案回放' })).toBeNull();

    await user.click(screen.getByText('排轴操作回放'));
    const region = screen.getByRole('region', { name: '方案回放' });
    expect(within(region).getByText('靶机 1')).toBeTruthy();
    expect(within(region).getByText(/战技\s*→\s*靶机 1/)).toBeTruthy();
  });
});
