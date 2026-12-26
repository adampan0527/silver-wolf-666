/**
 * @vitest-environment happy-dom
 * Component tests for planner ally portraits and navigation rail icon sizing.
 */
import { cleanup, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, test, vi } from 'vitest';
import type { Catalog } from '../src/characters/client';
import { NavRail } from '../src/shell/NavRail';
import SimulationWorkspace from '../src/training/SimulationWorkspace';
import type { CharacterStats, CharacterSummary } from '../src/training/client';

vi.mock('../src/characters/CharacterCard', () => ({
  CharacterPortrait: ({ character }: { character?: CharacterSummary }) => (
    <span data-testid="ally-portrait" data-character-id={character?.id ?? ''} />
  ),
}));

afterEach(cleanup);

const emptyStats: CharacterStats = {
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
};

const mockCatalog: Catalog = {
  game_version: '4.7.0',
  teams: [
    {
      id: 'team.1',
      name: '击破队',
      slots: ['character.1310', 'character.1306', null, null],
    },
  ],
  characters: [
    {
      id: 'character.1310',
      name: '流萤',
      element: 'Fire',
      path: 'Destruction',
      source_ids: ['1310'],
      stats: emptyStats,
    },
    {
      id: 'character.1306',
      name: '花火',
      element: 'Quantum',
      path: 'Harmony',
      source_ids: ['1306'],
      stats: emptyStats,
    },
  ],
  light_cones: [],
  relics: [],
  sets: {},
  properties: {},
};

describe('SimulationWorkspace ally portraits', () => {
  test('renders character portrait alongside each ally member when a team is selected', async () => {
    const user = userEvent.setup();
    render(
      <SimulationWorkspace
        catalog={mockCatalog}
        catalogLoading={false}
        accountRevision={0}
        formations={[]}
        formationIssue=""
        tab="match"
        onTabChange={vi.fn()}
        onEdit={vi.fn()}
        history={null}
      />,
    );

    const select = screen.getByLabelText('己方编队');
    await user.selectOptions(select, 'team.1');

    const list = screen.getByRole('list', { name: '己方成员' });
    const items = within(list).getAllByRole('listitem');
    expect(items).toHaveLength(2);

    expect(within(items[0]).getByText('流萤')).toBeTruthy();
    expect(
      within(items[0])
        .getByTestId('ally-portrait')
        .getAttribute('data-character-id'),
    ).toBe('character.1310');

    expect(within(items[1]).getByText('花火')).toBeTruthy();
    expect(
      within(items[1])
        .getByTestId('ally-portrait')
        .getAttribute('data-character-id'),
    ).toBe('character.1306');
  });
});

describe('NavRail icon sizing', () => {
  test('renders enlarged 28x28 navigation icons', () => {
    const { container } = render(
      <NavRail
        items={[
          { id: 'setup', name: '编队', shortName: '编队' },
          { id: 'simulation', name: '智能排轴', shortName: '排轴' },
        ]}
        activeId="simulation"
        onSelect={vi.fn()}
      />,
    );

    const icons = Array.from(container.querySelectorAll('img.navrail-icon'));
    expect(icons).toHaveLength(2);
    for (const icon of icons) {
      expect(icon.getAttribute('width')).toBe('28');
      expect(icon.getAttribute('height')).toBe('28');
    }
  });
});
