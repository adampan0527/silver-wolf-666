import { lazy, Suspense, useEffect, useRef, useState } from 'react';
import { CharacterPage } from '../characters/CharacterPage';
import { LightConePage } from '../characters/LightConePage';
import { RelicPage } from '../characters/RelicPage';
import { catalogError, characters } from '../characters/client';
import type { Catalog, SavedTeam } from '../characters/client';
import { RelicExportPage } from '../relic-export/RelicExportPage';
import { CommandPalette } from '../shell/CommandPalette';
import { NavRail } from '../shell/NavRail';
import { StatusBar } from '../shell/StatusBar';
import { TitleBar } from '../shell/TitleBar';
import type { ThemeMode } from '../shell/TitleBar';
import {
  accountError,
  gameAccounts,
  setAccountScope,
} from '../relic-export/accounts';
import type { AccountSelection } from '../relic-export/accounts';
import {
  enemyFormationError,
  enemyFormations,
} from '../team/enemyFormationClient';
import type { EnemyFormation } from '../team/enemyFormationClient';
import { TeamWorkspace } from '../team/TeamWorkspace';
import type { FormationSide } from '../team/TeamWorkspace';
import { History } from './History';
import type { SimulationTab } from './SimulationWorkspace';

const pages = [
  { id: 'setup', name: '编队', shortName: '编队' },
  { id: 'simulation', name: '智能排轴', shortName: '排轴' },
  { id: 'characters', name: '角色', shortName: '角色' },
  { id: 'relics', name: '遗器', shortName: '遗器' },
  { id: 'light-cones', name: '光锥库', shortName: '光锥' },
  { id: 'relic-export', name: '账号导入', shortName: '导入' },
] as const;

const EnemyFormations = lazy(() => import('../team/EnemyFormations'));
const SimulationWorkspace = lazy(() => import('./SimulationWorkspace'));

type Page = (typeof pages)[number]['id'];

const THEME_STORAGE_KEY = 'silver-wolf-666.theme';

function loadInitialTheme(): ThemeMode {
  try {
    const saved = localStorage.getItem(THEME_STORAGE_KEY);
    if (saved === 'light' || saved === 'dark') return saved;
  } catch {
    // Ignore storage access errors in restricted environments.
  }
  return 'dark';
}

export function Workbench() {
  const [theme, setTheme] = useState<ThemeMode>(loadInitialTheme);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [page, setPage] = useState<Page>('setup');
  const [formationSide, setFormationSide] = useState<FormationSide>('ally');
  const [simulationTab, setSimulationTab] = useState<SimulationTab>('match');
  const [formations, setFormations] = useState<EnemyFormation[]>();
  const [formationIssue, setFormationIssue] = useState('');
  const [catalog, setCatalog] = useState<Catalog>();
  const [catalogIssue, setCatalogIssue] = useState('');
  const [rosterIssue, setRosterIssue] = useState('');
  const [catalogBusy, setCatalogBusy] = useState(true);
  const [accountSelection, setAccountSelection] = useState<AccountSelection>();
  const [accountIssue, setAccountIssue] = useState('');
  const [archiveRevision, setArchiveRevision] = useState(0);
  const main = useRef<HTMLElement>(null);
  const requestedFocus = useRef(false);
  const currentRevision = useRef(0);
  const catalogRequest = useRef(0);

  const activeAccount = accountSelection?.accounts.find(
    ({ uid }) => uid === accountSelection.active_uid,
  );

  useEffect(() => {
    void loadAccounts();
    void loadEnemyFormations();
  }, []);

  async function loadEnemyFormations() {
    setFormationIssue('');
    try {
      setFormations(await enemyFormations.list());
    } catch (error) {
      setFormationIssue(enemyFormationError(error));
    }
  }

  function updateEnemyFormation(formation: EnemyFormation) {
    setFormations((current) => {
      const saved = current ?? [];
      return saved.some(({ id }) => id === formation.id)
        ? saved.map((item) => (item.id === formation.id ? formation : item))
        : [...saved, formation];
    });
  }

  async function loadAccounts() {
    setAccountIssue('');
    try {
      updateAccountSelection(await gameAccounts.list());
    } catch (error) {
      const message = accountError(error);
      setAccountIssue(message);
      setCatalogIssue(message);
      setCatalogBusy(false);
    }
  }

  function updateAccountSelection(next: AccountSelection, refresh = false) {
    const switched = accountSelection?.active_uid !== next.active_uid;
    setAccountScope(next.active_uid);
    setAccountSelection(next);
    if (switched) {
      currentRevision.current += 1;
      setArchiveRevision(currentRevision.current);
      setCatalog(undefined);
      setRosterIssue('');
    }
    if (switched || refresh) void loadCatalog();
  }

  async function loadCatalog(file?: File) {
    const request = ++catalogRequest.current;
    setCatalogBusy(true);
    setCatalogIssue('');
    try {
      if (file && file.size > 8 * 1024 * 1024) {
        setCatalogIssue('数据文件超过 8 MB，请选择项目生成的 catalog.json。');
        return;
      }
      const json = await file?.text();
      if (request !== catalogRequest.current) return;
      const next =
        json === undefined
          ? await characters.index()
          : await characters.importCatalog(json);
      if (request === catalogRequest.current) setCatalog(next);
    } catch (error) {
      if (request === catalogRequest.current)
        setCatalogIssue(catalogError(error));
    } finally {
      if (request === catalogRequest.current) setCatalogBusy(false);
    }
  }

  useEffect(() => {
    document.documentElement.dataset.theme = theme;
    try {
      localStorage.setItem(THEME_STORAGE_KEY, theme);
    } catch {
      // Ignore storage write errors.
    }
  }, [theme]);

  useEffect(() => {
    function onKeyDown(event: KeyboardEvent) {
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'k') {
        event.preventDefault();
        setPaletteOpen((open) => !open);
      }
    }
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, []);

  useEffect(() => {
    if (!requestedFocus.current) return;
    requestedFocus.current = false;
    main.current?.focus({ preventScroll: true });
    main.current?.scrollTo(0, 0);
  }, [page]);

  function navigate(next: Page) {
    if (next !== page) {
      requestedFocus.current = true;
      setPage(next);
      if (next === 'setup' && catalog) void refreshRoster();
    }
  }

  async function refreshRoster() {
    setRosterIssue('');
    try {
      const roster = await characters.roster();
      if (archiveRevision === currentRevision.current)
        setCatalog((current) => current && { ...current, characters: roster });
    } catch (error) {
      if (archiveRevision === currentRevision.current)
        setRosterIssue(catalogError(error));
    }
  }

  function updateCatalogTeam(team: SavedTeam) {
    if (archiveRevision !== currentRevision.current) return;
    setCatalog((current) => {
      if (!current) return current;
      const teams = current.teams.some(({ id }) => id === team.id)
        ? current.teams.map((item) => (item.id === team.id ? team : item))
        : [...current.teams, team];
      return { ...current, teams };
    });
  }

  const activePageName = pages.find(({ id }) => page === id)?.name ?? '';

  return (
    <div className="app-shell">
      <TitleBar
        pageTitle={activePageName}
        accountLabel={activeAccount?.remark}
        theme={theme}
        onToggleTheme={() =>
          setTheme((current) => (current === 'dark' ? 'light' : 'dark'))
        }
        onOpenPalette={() => setPaletteOpen(true)}
        onOpenAccount={() => navigate('relic-export')}
      />
      <NavRail items={pages} activeId={page} onSelect={navigate} />
      <main
        ref={main}
        className="workspace-viewport"
        tabIndex={-1}
        aria-label={activePageName}
      >
        <div className="workspace-inner">
          <div hidden={page !== 'setup'}>
            <TeamWorkspace
              catalog={catalog}
              accountRevision={archiveRevision}
              catalogStatus={
                catalogBusy ? (
                  <p role="status">正在读取角色库…</p>
                ) : (
                  <section className="field-zone">
                    <h3>己方</h3>
                    {catalogIssue && <p role="alert">{catalogIssue}</p>}
                    <button
                      type="button"
                      className="secondary"
                      onClick={() => navigate('characters')}
                    >
                      前往角色库
                    </button>
                  </section>
                )
              }
              onSaved={updateCatalogTeam}
              rosterIssue={rosterIssue}
              side={formationSide}
              onSideChange={setFormationSide}
              enemyContent={
                formations ? (
                  <Suspense fallback={<p role="status">正在打开敌方编队…</p>}>
                    <EnemyFormations
                      formations={formations}
                      onSaved={updateEnemyFormation}
                    />
                  </Suspense>
                ) : formationIssue ? (
                  <>
                    <p role="alert">{formationIssue}</p>
                    <button
                      type="button"
                      className="secondary"
                      onClick={() => void loadEnemyFormations()}
                    >
                      重试
                    </button>
                  </>
                ) : (
                  <p role="status">正在读取敌方编队…</p>
                )
              }
            />
          </div>
          <div hidden={page !== 'simulation'}>
            <Suspense fallback={<p role="status">正在打开智能排轴…</p>}>
              <SimulationWorkspace
                catalog={catalog}
                catalogLoading={catalogBusy}
                accountRevision={archiveRevision}
                formations={formations}
                formationIssue={formationIssue}
                tab={simulationTab}
                onTabChange={setSimulationTab}
                onEdit={(side) => {
                  setFormationSide(side);
                  navigate('setup');
                }}
                history={
                  page === 'simulation' &&
                  simulationTab === 'history' && <History />
                }
              />
            </Suspense>
          </div>
          {(page === 'characters' ||
            page === 'relics' ||
            page === 'light-cones') &&
            (catalog ? (
              page === 'characters' ? (
                <CharacterPage key={archiveRevision} catalog={catalog} />
              ) : page === 'relics' ? (
                <RelicPage key={archiveRevision} catalog={catalog} />
              ) : (
                <LightConePage key={archiveRevision} catalog={catalog} />
              )
            ) : (
              <section className="panel">
                <h2>正式服数据</h2>
                {catalogBusy ? (
                  <p role="status">正在读取数据…</p>
                ) : (
                  <>
                    <p role="status">{catalogIssue}</p>
                    {accountSelection && (
                      <>
                        <label className="catalog-file">
                          选择数据文件
                          <input
                            type="file"
                            accept=".json,application/json"
                            onChange={(event) => {
                              const file = event.target.files?.[0];
                              if (file) void loadCatalog(file);
                            }}
                          />
                        </label>
                        <p className="muted">
                          选择项目生成的 <code>catalog.json</code>
                          ，载入后可离线使用。
                        </p>
                      </>
                    )}
                  </>
                )}
              </section>
            ))}
          <div hidden={page !== 'relic-export'}>
            <RelicExportPage
              selection={accountSelection}
              accountIssue={accountIssue}
              onRetry={() => void loadAccounts()}
              onSelection={updateAccountSelection}
              onImported={({ selection, uid }) => {
                updateAccountSelection(
                  selection,
                  uid === selection.active_uid || uid === null,
                );
              }}
            />
          </div>
        </div>
      </main>
      <StatusBar
        gameVersion={catalog?.game_version}
        characterCount={catalog?.characters.length}
        accountLabel={activeAccount?.remark}
        theme={theme}
      />
      <CommandPalette
        open={paletteOpen}
        pages={pages}
        theme={theme}
        onNavigate={navigate}
        onSelectSide={(side) => {
          setFormationSide(side);
          navigate('setup');
        }}
        onToggleTheme={() =>
          setTheme((current) => (current === 'dark' ? 'light' : 'dark'))
        }
        onClose={() => setPaletteOpen(false)}
      />
    </div>
  );
}
