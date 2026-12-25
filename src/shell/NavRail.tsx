/** Fixed 52px left navigation rail with 2px Data Cyan active indicator bar. */
import type { ReactNode } from 'react';
import {
  CharacterIcon,
  ImportIcon,
  LightConeIcon,
  PlannerIcon,
  RelicIcon,
  TeamIcon,
} from './Icons';

export interface NavItem<T extends string = string> {
  id: T;
  name: string;
  shortName?: string;
}

const iconFor = (id: string): ReactNode => {
  switch (id) {
    case 'setup':
      return <TeamIcon />;
    case 'simulation':
      return <PlannerIcon />;
    case 'characters':
      return <CharacterIcon />;
    case 'relics':
      return <RelicIcon />;
    case 'light-cones':
      return <LightConeIcon />;
    case 'relic-export':
      return <ImportIcon />;
    default:
      return null;
  }
};

export function NavRail<T extends string>({
  items,
  activeId,
  onSelect,
}: {
  items: readonly NavItem<T>[];
  activeId: T;
  onSelect: (id: T) => void;
}) {
  return (
    <nav className="navrail" aria-label="工作台">
      {items.map(({ id, name, shortName }) => {
        const active = id === activeId;
        return (
          <button
            key={id}
            type="button"
            className="navrail-btn"
            aria-label={name}
            title={name}
            aria-current={active ? 'page' : undefined}
            onClick={() => onSelect(id)}
          >
            {iconFor(id)}
            <span className="navrail-label">{shortName ?? name}</span>
          </button>
        );
      })}
    </nav>
  );
}
