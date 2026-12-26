/** Fixed 52px left navigation rail with 2px Data Cyan active indicator bar. */
import navCharactersIcon from '../assets/icons/nav-characters.png';
import navImportIcon from '../assets/icons/nav-import.png';
import navLightconesIcon from '../assets/icons/nav-lightcones.png';
import navPlannerIcon from '../assets/icons/nav-planner.png';
import navRelicsIcon from '../assets/icons/nav-relics.png';
import navTeamIcon from '../assets/icons/nav-team.png';

export interface NavItem<T extends string = string> {
  id: T;
  name: string;
  shortName?: string;
}

const iconFor = (id: string): string | undefined => {
  switch (id) {
    case 'setup':
      return navTeamIcon;
    case 'simulation':
      return navPlannerIcon;
    case 'characters':
      return navCharactersIcon;
    case 'relics':
      return navRelicsIcon;
    case 'light-cones':
      return navLightconesIcon;
    case 'relic-export':
      return navImportIcon;
    default:
      return undefined;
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
        const icon = iconFor(id);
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
            {icon && (
              <img
                className="navrail-icon"
                src={icon}
                alt=""
                width={20}
                height={20}
                aria-hidden="true"
              />
            )}
            <span className="navrail-label">{shortName ?? name}</span>
          </button>
        );
      })}
    </nav>
  );
}
