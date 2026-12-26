/**
 * @vitest-environment happy-dom
 * Regression tests for Account Import loading feedback and Archiver connection diagnostics.
 */
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, test, vi } from 'vitest';
import { RelicExportPage } from '../src/relic-export/RelicExportPage';

const invokeMock = vi.fn<(cmd: string, args?: unknown) => Promise<unknown>>();

vi.mock('@tauri-apps/api/core', () => ({
  invoke: (cmd: string, args?: unknown) => invokeMock(cmd, args),
}));

class FakeWebSocket {
  static instances: FakeWebSocket[] = [];
  onopen: (() => void) | null = null;
  onclose: (() => void) | null = null;
  onmessage: ((event: MessageEvent<unknown>) => void) | null = null;
  closed = false;

  constructor(public readonly url: string) {
    FakeWebSocket.instances.push(this);
  }

  close() {
    this.closed = true;
  }
}

function renderPage() {
  return render(
    <RelicExportPage
      selection={{ active_uid: null, accounts: [] }}
      accountIssue=""
      onRetry={vi.fn()}
      onSelection={vi.fn()}
      onImported={vi.fn()}
    />,
  );
}

beforeEach(() => {
  FakeWebSocket.instances = [];
  invokeMock.mockReset();
  vi.useFakeTimers();
  vi.stubGlobal('WebSocket', FakeWebSocket);
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

describe('RelicExportPage loading feedback and connection diagnostics', () => {
  test('shows distinct loading states before connected and only shows login prompt after WebSocket opens', async () => {
    let resolveOpen!: () => void;
    invokeMock.mockImplementation((cmd) => {
      if (cmd === 'archiver_open') {
        return new Promise<void>((resolve) => {
          resolveOpen = resolve;
        });
      }
      if (cmd === 'archiver_status') {
        return Promise.resolve({
          process_running: true,
          port_listening: false,
        });
      }
      return Promise.resolve(null);
    });

    renderPage();
    fireEvent.click(screen.getByRole('button', { name: '获取账号信息' }));

    const connectingButton = screen.getByRole('button', { name: '正在连接…' });
    expect(connectingButton.getAttribute('aria-busy')).toBe('true');
    expect(screen.getByRole('button', { name: '取消' })).toBeTruthy();
    expect(screen.getByText('正在连接本机 Archiver…')).toBeTruthy();
    expect(screen.queryByText(/现在可以登录游戏/)).toBeNull();

    await act(async () => {
      FakeWebSocket.instances[0].onclose?.();
      await Promise.resolve();
    });

    expect(
      screen.getByRole('button', { name: '正在启动 Archiver…' }),
    ).toBeTruthy();
    expect(screen.getByRole('button', { name: '取消' })).toBeTruthy();
    expect(
      within(screen.getByRole('status')).getByText('正在启动 Archiver…'),
    ).toBeTruthy();
    expect(screen.getByText(/如系统弹出管理员权限确认/)).toBeTruthy();
    expect(screen.queryByText(/现在可以登录游戏/)).toBeNull();

    await act(async () => {
      resolveOpen();
      await Promise.resolve();
    });

    expect(
      screen.getByRole('button', { name: '正在加载 Archiver…' }),
    ).toBeTruthy();
    expect(screen.getByText('正在等待 Archiver 就绪…')).toBeTruthy();
    expect(screen.getByText(/暂勿提前登录游戏/)).toBeTruthy();
    expect(screen.queryByText(/现在可以登录游戏/)).toBeNull();

    await act(async () => {
      FakeWebSocket.instances[1].onopen?.();
      await vi.advanceTimersByTimeAsync(500);
    });

    expect(screen.getByRole('button', { name: '等待游戏登录…' })).toBeTruthy();
    expect(screen.getByText('已连接 Archiver，等待获取账号信息…')).toBeTruthy();
    expect(screen.getByText(/现在可以登录游戏/)).toBeTruthy();
  });

  test('fails fast when Windows elevation prompt is canceled', async () => {
    invokeMock.mockImplementation((cmd) => {
      if (cmd === 'archiver_open') return Promise.reject('elevation_canceled');
      return Promise.resolve(null);
    });

    renderPage();
    fireEvent.click(screen.getByRole('button', { name: '获取账号信息' }));

    await act(async () => {
      FakeWebSocket.instances[0].onclose?.();
      await vi.runAllTimersAsync();
    });

    expect(screen.getByRole('alert').textContent).toContain(
      '已取消管理员权限授权',
    );
    const retryButton = screen.getByRole('button', { name: '获取账号信息' });
    expect((retryButton as HTMLButtonElement).disabled).toBe(false);
  });

  test('fails fast when launched Archiver process exits before opening port 23313', async () => {
    invokeMock.mockImplementation((cmd) => {
      if (cmd === 'archiver_open') return Promise.resolve(null);
      if (cmd === 'archiver_status') {
        return Promise.resolve({
          process_running: false,
          port_listening: false,
        });
      }
      return Promise.resolve(null);
    });

    renderPage();
    fireEvent.click(screen.getByRole('button', { name: '获取账号信息' }));

    await act(async () => {
      FakeWebSocket.instances[0].onclose?.();
      await Promise.resolve();
    });
    await act(async () => {
      FakeWebSocket.instances[1].onclose?.();
      await vi.advanceTimersByTimeAsync(500);
    });
    await act(async () => {
      FakeWebSocket.instances[2].onclose?.();
      await Promise.resolve();
    });

    expect(screen.getByRole('alert').textContent).toContain(
      'Archiver 进程已退出',
    );
  });

  test('reports local proxy/loopback diagnostic when port 23313 is listening on timeout', async () => {
    invokeMock.mockImplementation((cmd) => {
      if (cmd === 'archiver_open') return Promise.resolve(null);
      if (cmd === 'archiver_status') {
        return Promise.resolve({
          process_running: true,
          port_listening: true,
        });
      }
      return Promise.resolve(null);
    });

    renderPage();
    fireEvent.click(screen.getByRole('button', { name: '获取账号信息' }));

    await act(async () => {
      await vi.advanceTimersByTimeAsync(66_000);
    });

    const alertText = screen.getByRole('alert').textContent ?? '';
    expect(alertText).toContain('本机 23313 端口已启动');
    expect(alertText).toContain('127.0.0.1');
  });
});
