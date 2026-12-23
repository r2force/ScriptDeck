// Unit-тесты чистой логики визуального контракта (запускаются через `node --test`
// без браузера, без установленных npm-пакетов в корне и без доступа к SCM).
// Браузерный прогон самого scripts/visual-check.mjs делается отдельным шагом CI.

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import vm from 'node:vm';
import { fileURLToPath } from 'node:url';

import {
  ALLOWED_IPC,
  BROWSER_DISCLAIMER,
  VIEWPORTS,
  buildMockScript,
  checkContract,
  expectedPanelColumns,
  extractDevtoolsWs,
  findDisallowedIpc,
  mockDeck,
  parseCliArgs,
  pickChromeBinary,
  readTauriCsp,
  resolveStaticPath,
} from './visual-check.mjs';

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

function goodPanelFacts(width) {
  return {
    kind: 'panel',
    width,
    height: width === 760 ? 560 : 820,
    docScrollWidth: width,
    deckVisible: true,
    bodyFontFamily: '"Onest Variable", sans-serif',
    h1Text: 'Панель скриптов',
    cardCount: 8,
    firstRowCards: expectedPanelColumns(width),
    cardsOutsideViewport: 0,
    logBoxPresent: true,
    logBoxDefaultMarginBottom: '0px',
    logBoxSpacedMarginBottom: '12px',
    jsErrors: [],
  };
}

function goodDialogFacts(width) {
  const height = width === 760 ? 560 : 820;
  const narrow = width <= 960;
  const clientWidth = narrow ? width - 86 : 474;
  return {
    kind: 'dialog',
    width,
    height,
    docScrollWidth: width,
    deckVisible: true,
    bodyFontFamily: '"Onest Variable", sans-serif',
    h1Text: 'Панель скриптов',
    dialogVisible: true,
    dialogFitsWidth: true,
    dialogLeft: Math.round(width * 0.02),
    dialogRight: width - Math.round(width * 0.02),
    dialogWidthRatio: 0.94,
    formScrollWidth: narrow ? width - 60 : width - 140,
    formClientWidth: narrow ? width - 60 : width - 140,
    fieldsOutsideDialog: 0,
    cronParentTag: 'FORM',
    cronInsidePair: false,
    cronDisplay: narrow ? 'flex' : 'grid',
    cronPlaceholder: '0 20 * * *',
    cronInputWidth: narrow ? clientWidth - 28 : 290,
    cronFieldClientWidth: narrow ? clientWidth : 474,
    paletteOverflow: 0,
    actionsFitDialog: true,
    jsErrors: [],
  };
}

test('visual-check explicitly states it runs Chromium and not WebView2', () => {
  assert.match(BROWSER_DISCLAIMER, /Chromium/);
  assert.match(BROWSER_DISCLAIMER, /НЕ в WebView2/);
  assert.deepEqual(VIEWPORTS.map((v) => v.width), [1280, 1024, 960, 760]);
  assert.equal(Math.min(...VIEWPORTS.map((v) => v.width)), 760);
});

test('expected panel columns follow the real .pads media queries at 760px and 1000px', () => {
  assert.equal(expectedPanelColumns(1280), 4);
  assert.equal(expectedPanelColumns(1024), 4);
  assert.equal(expectedPanelColumns(960), 4);
  assert.equal(expectedPanelColumns(761), 4);
  assert.equal(expectedPanelColumns(760), 2);
});

test('baseline facts from the real layout pass checkContract for all viewports', () => {
  for (const vp of VIEWPORTS) {
    assert.deepEqual(checkContract(goodPanelFacts(vp.width)), []);
    assert.deepEqual(checkContract(goodDialogFacts(vp.width)), []);
  }
  for (const key of ['schedule', 'journal', 'settings', 'help']) {
    const h1 = { schedule: 'Расписание', journal: 'Журнал', settings: 'Настройки', help: 'Справка' }[key];
    const facts = {
      kind: 'tab',
      key,
      expectedH1: h1,
      h1Text: h1,
      width: 760,
      height: 560,
      docScrollWidth: 760,
      deckVisible: true,
      bodyFontFamily: '"Onest Variable", sans-serif',
      surfaceFits: true,
      rowsOutside: 0,
      entryCount: key === 'journal' ? 4 : 0,
      scheduleCards: key === 'schedule' ? 1 : 0,
      jsErrors: [],
    };
    assert.deepEqual(checkContract(facts), []);
  }
});

test('visual contract catches horizontal page scroll when logic changes markup', () => {
  const facts = { ...goodDialogFacts(760), docScrollWidth: 940 };
  const problems = checkContract(facts);
  assert.equal(problems.length >= 1, true);
  assert.match(problems.join(' '), /горизонтальная прокрутка/);
});

test('visual contract catches cron field overflowing dialog on narrow screens', () => {
  const facts = { ...goodDialogFacts(760), cronInputWidth: 700, fieldsOutsideDialog: 1 };
  const problems = checkContract(facts).join('\n');
  assert.match(problems, /полей ввода\/выбора вылезают/);
  assert.match(problems, /не растянуто по ширине карточки cron|ширина 700px/);
});

test('visual contract catches cronInput stuck at narrow fixed width on mobile breakpoint', () => {
  const facts = { ...goodDialogFacts(960), cronInputWidth: 290 };
  assert.match(checkContract(facts).join('\n'), /не растянуто по ширине карточки cron/);
});

test('visual contract catches loss of the <=960px media query for .cronField display', () => {
  const facts = { ...goodDialogFacts(960), cronDisplay: 'grid' };
  assert.match(checkContract(facts).join('\n'), /медиа-запрос.*flex/);
});

test('visual contract catches desktop cron column collapsed to tiny input', () => {
  const facts = { ...goodDialogFacts(1280), cronInputWidth: 120 };
  assert.match(checkContract(facts).join('\n'), /minmax\(230px, 290px\)/);
});

test('visual contract rejects .cronField moved into .pair or nested in a non-form div', () => {
  assert.match(checkContract({ ...goodDialogFacts(1280), cronInsidePair: true }).join('\n'), /\.pair/);
  assert.match(checkContract({ ...goodDialogFacts(1280), cronParentTag: 'DIV' }).join('\n'), /<DIV>/);
});

test('visual contract catches broken button grid on minimal 760px window', () => {
  const problems = checkContract({ ...goodPanelFacts(760), firstRowCards: 4 }).join('\n');
  assert.match(problems, /4 карточек вместо 2/);
});

test('visual contract catches cards overflowing the window width', () => {
  assert.match(checkContract({ ...goodPanelFacts(760), cardsOutsideViewport: 2 }).join('\n'), /карточек \.pad выходят/);
});

test('visual contract catches lost 12px spacing between run log boxes (the moved inline style)', () => {
  assert.match(checkContract({ ...goodPanelFacts(1280), logBoxSpacedMarginBottom: '0px' }).join('\n'), /margin-bottom: 12px/);
});

test('visual contract catches preflight or CSS reset unexpectedly spacing single logBox', () => {
  assert.match(checkContract({ ...goodPanelFacts(1280), logBoxDefaultMarginBottom: '16px' }).join('\n'), /ожидался 0px/);
});

test('visual contract catches hidden .deck, missing Onest font and unhandled JS exceptions', () => {
  const facts = { ...goodPanelFacts(1280), deckVisible: false, bodyFontFamily: 'Arial', jsErrors: ['TypeError: mock boom'] };
  const problems = checkContract(facts).join('\n');
  assert.match(problems, /\.deck не отображается/);
  assert.match(problems, /Onest/);
  assert.match(problems, /необработанные JS-ошибки/);
});

test('visual contract catches unreachable footer buttons or overflowing icon palette', () => {
  assert.match(checkContract({ ...goodDialogFacts(760), actionsFitDialog: false }).join('\n'), /«Отмена»\/«Сохранить»/);
  assert.match(checkContract({ ...goodDialogFacts(1280), paletteOverflow: 3 }).join('\n'), /палитры/);
});

test('visual contract catches journal rows overflowing .surface and empty schedule cards', () => {
  assert.match(checkContract({
    kind: 'tab', key: 'journal', expectedH1: 'Журнал', h1Text: 'Журнал',
    width: 760, docScrollWidth: 760, deckVisible: true, bodyFontFamily: 'Onest Variable',
    surfaceFits: true, rowsOutside: 3, entryCount: 4, jsErrors: [],
  }).join('\n'), /выходят за правый край рабочей области/);
  assert.match(checkContract({
    kind: 'tab', key: 'schedule', expectedH1: 'Расписание', h1Text: 'Расписание',
    width: 1280, docScrollWidth: 1280, deckVisible: true, bodyFontFamily: 'Onest Variable',
    surfaceFits: true, rowsOutside: 0, entryCount: 0, scheduleCards: 0, jsErrors: [],
  }).join('\n'), /нет ни одной карточки \.pref/);
});

test('checkContract handles malformed input without throwing', () => {
  assert.deepEqual(checkContract(null), ['пустой снимок фактов DOM']);
  assert.equal(checkContract({ kind: 'weird' }).some((s) => s.includes('неизвестный вид сценария')), true);
});

test('mock bridge answers read-only calls in a sandbox and records forbidden calls for IPC whitelist', async () => {
  const sandbox = { window: {} };
  vm.runInNewContext(buildMockScript(mockDeck()), sandbox, { timeout: 1000 });
  const bridge = sandbox.window.__TAURI_INTERNALS__;
  assert.ok(bridge, 'window.__TAURI_INTERNALS__ must exist before page scripts run');
  assert.equal(typeof bridge.transformCallback, 'function');
  assert.equal(typeof bridge.convertFileSrc, 'function');

  const loaded = await bridge.invoke('get_deck');
  assert.equal(loaded.recovered, false);
  assert.equal(loaded.deck.buttons.length, 8);
  const status = await bridge.invoke('journal_status');
  assert.equal(status.unlocked, true);
  const page = await bridge.invoke('get_runs');
  assert.equal(page.locked, false);
  assert.equal(page.rows.length, 4);
  const cron = await bridge.invoke('preview_cron', { expression: '0 20 * * *', count: 5 });
  assert.equal(cron.length, 5);

  // Никакие аргументы (в том числе command) не сохраняются и не логируются в calls.
  await bridge.invoke('run_button', { buttonId: 'btn-1', command: 'secret-cmd' });
  await bridge.invoke('install_service');
  const disallowed = findDisallowedIpc(sandbox.window.__visualIpcCalls);
  assert.deepEqual(disallowed, ['install_service', 'run_button']);
  for (const item of sandbox.window.__visualIpcCalls) assert.equal(typeof item, 'string');
});

test('IPC whitelist forbids service install/uninstall, button execution and deck writes', () => {
  assert.deepEqual(findDisallowedIpc(['get_deck', 'service_status', 'journal_status', 'get_runs', 'preview_cron']), []);
  assert.deepEqual(
    findDisallowedIpc(['get_deck', 'install_service', 'uninstall_service', 'run_button', 'put_deck']),
    ['install_service', 'put_deck', 'run_button', 'uninstall_service'],
  );
  assert.ok(!ALLOWED_IPC.has('install_service'));
  assert.ok(!ALLOWED_IPC.has('uninstall_service'));
  assert.ok(!ALLOWED_IPC.has('run_button'));
  assert.ok(!ALLOWED_IPC.has('put_deck'));
});

test('pickChromeBinary prefers an existing CHROME_BIN and falls back to PATH candidates', () => {
  const existing = new Set(['/opt/custom/chrome', '/usr/bin/chromium']);
  const exists = (p) => existing.has(p);
  assert.equal(
    pickChromeBinary({ env: { CHROME_BIN: '/opt/custom/chrome', PATH: '/usr/bin' }, exists, pathDirs: ['/usr/bin'], platform: 'linux' }),
    '/opt/custom/chrome',
  );
  assert.equal(
    pickChromeBinary({ env: { PATH: '/usr/bin' }, exists, pathDirs: ['/usr/bin'], platform: 'linux' }),
    '/usr/bin/chromium',
  );
});

test('pickChromeBinary fails clearly for a broken CHROME_BIN and returns null when nothing exists', () => {
  assert.throws(
    () => pickChromeBinary({ env: { CHROME_BIN: '/missing/chrome' }, exists: () => false, pathDirs: [], platform: 'linux' }),
    /CHROME_BIN/,
  );
  assert.equal(pickChromeBinary({ env: {}, exists: () => false, pathDirs: [], platform: 'linux' }), null);
});

test('parseCliArgs parses flags, keeps repo-root default dist, and rejects unknown or incomplete flags', () => {
  const defaults = parseCliArgs([]);
  assert.equal(defaults.dist, path.join(REPO_ROOT, 'frontend/dist'));
  assert.equal(defaults.out, null);
  const custom = parseCliArgs(['--dist', './custom-dist', '--out', './shots', '--chrome', '/bin/chrome']);
  assert.equal(custom.dist, path.resolve('./custom-dist'));
  assert.equal(custom.out, path.resolve('./shots'));
  assert.equal(custom.chrome, '/bin/chrome');
  assert.throws(() => parseCliArgs(['--puppeteer']), /Неизвестный аргумент/);
  assert.throws(() => parseCliArgs(['--out']), /требует значения/);
});

test('resolveStaticPath confines requests to distDir, blocks traversal and serves SPA fallback only without extension', () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'sd-static-test-'));
  try {
    fs.mkdirSync(path.join(tmp, 'assets'));
    fs.writeFileSync(path.join(tmp, 'index.html'), '<html></html>');
    fs.writeFileSync(path.join(tmp, 'assets', 'app.css'), 'body{}');
    assert.equal(resolveStaticPath(tmp, '/'), path.join(tmp, 'index.html'));
    assert.equal(resolveStaticPath(tmp, '/index.html'), path.join(tmp, 'index.html'));
    assert.equal(resolveStaticPath(tmp, '/assets/app.css'), path.join(tmp, 'assets', 'app.css'));
    // %2f переживает URL-парсер и раскодируется уже в decodeURIComponent: проверяем, что выход из корня ловится.
    assert.equal(resolveStaticPath(tmp, '/..%2f..%2fsecret.txt'), null);
    assert.equal(resolveStaticPath(tmp, '/assets/..%2f..%2fsecret.txt'), null);
    // Браузерный URL нормализует /../../etc/passwd -> /etc/passwd внутри dist (не в корень ОС).
    for (const url of ['/../../etc/passwd', '/%2e%2e/%2e%2e/passwd', '/..%2f..%2fetc/passwd']) {
      const got = resolveStaticPath(tmp, url);
      if (got !== null) {
        const rel = path.relative(tmp, got);
        assert.equal(rel.startsWith('..') || path.isAbsolute(rel), false, `escaped dist root for ${url}: ${got}`);
      }
    }
    assert.equal(resolveStaticPath(tmp, '/assets/missing.css'), null);
    assert.equal(resolveStaticPath(tmp, '/journal'), path.join(tmp, 'index.html'));
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('readTauriCsp reads the repository CSP with CSP-compatible inline style allowance', () => {
  const csp = readTauriCsp(path.join(REPO_ROOT, 'src-tauri/tauri.conf.json'));
  assert.ok(csp, 'tauri.conf.json должен содержать app.security.csp');
  assert.match(csp, /script-src 'self'/);
  assert.match(csp, /style-src 'self' 'unsafe-inline'/);
  assert.equal(readTauriCsp('/ignored', () => '{broken'), null);
  assert.equal(readTauriCsp('/ignored', () => '{"app":{}}'), null);
});

test('extractDevtoolsWs pulls the WebSocket URL out of noisy Chromium stderr', () => {
  const stderr = '[123:456:INFO] dbus error noise\nDevTools listening on ws://127.0.0.1:49123/devtools/browser/deadbeef-1234\nmore noise';
  assert.equal(extractDevtoolsWs(stderr), 'ws://127.0.0.1:49123/devtools/browser/deadbeef-1234');
  assert.equal(extractDevtoolsWs('no devtools line'), null);
});
