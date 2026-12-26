/**
 * Account management and Reliquary Archiver snapshot import page.
 */
import { useEffect, useRef, useState } from 'react';
import { AccountPanel } from './AccountPanel';
import {
  ExportProgressBanner,
  ImportSummary,
  SnapshotSummary,
  exportStageLabels,
} from './ExportFeedback';
import type { ActiveExportStage } from './ExportFeedback';
import { accountError, gameAccounts } from './accounts';
import type { AccountSelection } from './accounts';
import {
  chooseArchiver,
  importAccount,
  readRelicExportFile,
  receiveAccount,
  saveRelicExport,
} from './client';
import type { ExportOrigin, ImportedAccount, RelicExport } from './client';
import './relic-export.css';

type ExportState =
  | { kind: 'idle' | ActiveExportStage }
  | { kind: 'error'; message: string }
  | {
      kind: 'ready';
      result: RelicExport;
      snapshot: string;
      origin: ExportOrigin;
    };

export function RelicExportPage({
  selection,
  accountIssue,
  onRetry,
  onSelection,
  onImported,
}: {
  selection?: AccountSelection;
  accountIssue: string;
  onRetry: () => void;
  onSelection: (selection: AccountSelection) => void;
  onImported: (result: ImportedAccount) => void;
}) {
  const [state, setState] = useState<ExportState>({ kind: 'idle' });
  const [copyStatus, setCopyStatus] = useState('');
  const [importing, setImporting] = useState(false);
  const [importError, setImportError] = useState('');
  const [imported, setImported] = useState<ImportedAccount>();
  const [archiverChoice, setArchiverChoice] = useState<
    { kind: 'choosing' | 'saved' } | { kind: 'error'; message: string }
  >();
  const [managing, setManaging] = useState(false);
  const [managementIssue, setManagementIssue] = useState('');
  const activeRequest = useRef<AbortController>(null);
  const fileInput = useRef<HTMLInputElement>(null);
  const linkInput = useRef<HTMLInputElement>(null);
  const receiving =
    state.kind === 'connecting' ||
    state.kind === 'opening' ||
    state.kind === 'starting' ||
    state.kind === 'waiting';
  const activeStage: ActiveExportStage | null =
    state.kind !== 'idle' && state.kind !== 'error' && state.kind !== 'ready'
      ? state.kind
      : null;
  const busy =
    activeStage !== null ||
    importing ||
    managing ||
    archiverChoice?.kind === 'choosing';

  useEffect(() => () => activeRequest.current?.abort(), []);

  async function manage(operation: () => Promise<AccountSelection>) {
    setManaging(true);
    setManagementIssue('');
    try {
      onSelection(await operation());
    } catch (error) {
      setManagementIssue(accountError(error));
    } finally {
      setManaging(false);
    }
  }

  async function selectArchiver() {
    setArchiverChoice({ kind: 'choosing' });
    try {
      setArchiverChoice(
        (await chooseArchiver()) ? { kind: 'saved' } : undefined,
      );
    } catch (error) {
      setArchiverChoice({
        kind: 'error',
        message: error instanceof Error ? error.message : '无法更换 Archiver。',
      });
    }
  }

  async function receive(file?: File) {
    if (activeRequest.current) return;
    const request = new AbortController();
    activeRequest.current = request;
    setCopyStatus('');
    setImported(undefined);
    setImportError('');
    setState({ kind: file ? 'saving' : 'connecting' });
    try {
      const origin = file ? 'file' : 'live';
      const snapshot = file
        ? await readRelicExportFile(file)
        : await receiveAccount(request.signal, (kind) => setState({ kind }));
      request.signal.throwIfAborted();
      setState({ kind: 'saving' });
      const result = await saveRelicExport(snapshot, origin);
      if (!request.signal.aborted)
        setState({ kind: 'ready', result, snapshot, origin });
    } catch (error) {
      if (!request.signal.aborted) {
        setState({
          kind: 'error',
          message:
            error instanceof Error ? error.message : '读取账号快照失败。',
        });
      }
    } finally {
      if (activeRequest.current === request) activeRequest.current = null;
    }
  }

  async function applySnapshot() {
    if (state.kind !== 'ready' || activeRequest.current) return;
    const request = new AbortController();
    activeRequest.current = request;
    setImporting(true);
    setImportError('');
    setImported(undefined);
    try {
      const result = await importAccount(state.snapshot, state.origin);
      if (!request.signal.aborted) {
        onImported(result);
        setImported(result);
      }
    } catch (error) {
      if (!request.signal.aborted) {
        setImportError(
          error instanceof Error ? error.message : '导入存档失败。',
        );
      }
    } finally {
      if (activeRequest.current === request) activeRequest.current = null;
      if (!request.signal.aborted) setImporting(false);
    }
  }

  function cancel() {
    activeRequest.current?.abort();
    activeRequest.current = null;
    setState({ kind: 'idle' });
  }

  async function copyLink(link: string) {
    try {
      await navigator.clipboard.writeText(link);
      setCopyStatus('链接已复制');
    } catch {
      linkInput.current?.focus();
      linkInput.current?.select();
      setCopyStatus('无法访问剪贴板。链接已选中，可按 Ctrl+C 复制。');
    }
  }

  return (
    <div className="account-workspace">
      <AccountPanel
        selection={selection}
        issue={managementIssue || accountIssue}
        busy={busy}
        onRetry={onRetry}
        onSelect={(uid) => void manage(() => gameAccounts.select(uid))}
        onRename={(uid, remark) =>
          void manage(() => gameAccounts.rename(uid, remark))
        }
      />
      <section className="panel" aria-labelledby="relic-export-title">
        <div className="import-hero-banner">
          <h2 id="relic-export-title">账号导入</h2>
          <p className="import-hero-sub">
            通过本机 Archiver 同步角色、光锥与遗器快照，或导入离线 JSON 文件。
          </p>
        </div>
        <div className="form-actions">
          <button
            type="button"
            className="btn-primary"
            disabled={busy}
            aria-busy={activeStage !== null}
            onClick={() => void receive()}
          >
            {activeStage ? (
              <>
                <span className="export-spinner" aria-hidden="true" />
                {exportStageLabels[activeStage].button}
              </>
            ) : (
              '获取账号信息'
            )}
          </button>
          {receiving && (
            <button type="button" className="secondary" onClick={cancel}>
              取消
            </button>
          )}
        </div>
        {state.kind === 'error' ? (
          <p className="outcome-defeat" role="alert">
            {state.message}
          </p>
        ) : activeStage ? (
          <ExportProgressBanner stage={activeStage} />
        ) : null}
        {state.kind === 'ready' && (
          <>
            <SnapshotSummary result={state.result} />
            <div className="form-actions">
              <button
                type="button"
                disabled={
                  busy || !selection || state.result.account?.uid === null
                }
                onClick={() => void applySnapshot()}
              >
                {state.result.account ? '导入角色与装备' : '导入遗器'}
              </button>
            </div>
            {state.result.account?.uid === null && (
              <p className="outcome-defeat" role="alert">
                账号快照缺少 UID，请重新导出完整账号快照。
              </p>
            )}
            {importing && <p role="status">正在写入存档…</p>}
            {importError && (
              <p className="outcome-defeat" role="alert">
                {importError}
              </p>
            )}
            {imported && (
              <ImportSummary
                result={imported}
                account={Boolean(state.result.account)}
              />
            )}
            <label className="relic-export-link">
              本地文件链接
              <input ref={linkInput} readOnly value={state.result.file_url} />
            </label>
            <div className="form-actions">
              <button
                type="button"
                className="secondary"
                onClick={() => void copyLink(state.result.file_url)}
              >
                复制链接
              </button>
              <span role="status">{copyStatus}</span>
            </div>
          </>
        )}
        <div className="form-actions">
          <button
            type="button"
            className="secondary"
            disabled={busy}
            aria-describedby="archiver-choice-hint"
            onClick={() => void selectArchiver()}
          >
            更换 Archiver
          </button>
          <span id="archiver-choice-hint" className="muted">
            软件已为你配置好
            Archiver，直接获取账号信息即可。只有需要使用其他版本时才更换。
          </span>
        </div>
        {archiverChoice?.kind === 'saved' && (
          <p role="status">已保存所选程序，下次启动 Archiver 时生效。</p>
        )}
        {archiverChoice?.kind === 'error' && (
          <p className="outcome-defeat" role="alert">
            {archiverChoice.message}
          </p>
        )}
        <details className="account-import-options">
          <summary>导入选项</summary>
          <div className="form-actions">
            <button
              type="button"
              className="secondary"
              disabled={busy}
              onClick={() => fileInput.current?.click()}
            >
              选择导出 JSON
            </button>
          </div>
          <input
            ref={fileInput}
            type="file"
            accept=".json,application/json"
            hidden
            onChange={(event) => {
              const file = event.target.files?.[0];
              event.target.value = '';
              if (file) void receive(file);
            }}
          />
        </details>
      </section>
    </div>
  );
}
