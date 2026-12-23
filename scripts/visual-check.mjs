// Браузерный контракт вёрстки ScriptDeck (ТОЛЬКО Chromium/Chrome, НЕ WebView2).
//
// Зачем нужен этот скрипт: логику (хуки, состояние, cron) уже проверяют
// unit-тесты Vitest, а эта проверка ловит то, что видит человек в окне 1280x820
// и на минимальном окне 760x560:
//   - не вылезают ли поля диалога и строки журнала за правый край панели;
//   - не появляется ли горизонтальная прокрутка окна;
//   - держится ли адаптивность сетки кнопок и карточки cron на ширинах 1280/1024/960/760;
//   - остаются ли кнопки «Отмена»/«Сохранить» доступны в нижней панели диалога;
//   - загружается ли шрифт Onest и не перебивает ли CSS-сброс собственные стили deck.css;
//   - не вызывается ли при визуальном осмотре что-то опасное (установка службы, запуск кнопок).
//
// Как это работает безопасно:
//   - раздаётся только статическая папка frontend/dist по http://127.0.0.1 (случайный порт),
//     с тем же Content-Security-Policy, что задан в src-tauri/tauri.conf.json;
//   - в страницу ДО скриптов внедряется window.__TAURI_INTERNALS__ с синтетическим моком
//     (Tauri-процесс не запускается, WebView2 не запускается, файлы deck.json пользователя
//     не читаются и не пишутся, SCM/служба не трогаются, системные диалоги не открываются);
//   - разрешён только белый список read-only IPC-имён внутри мока: любой вызов вне него
//     (например install_service, run_button, put_deck) фиксируется как провал проверки.
//
// Запуск:
//   node scripts/visual-check.mjs                       # dist в ./frontend/dist, PNG во временной папке
//   node scripts/visual-check.mjs --out /tmp/visual     # скриншоты + report.json в указанную папку
//   CHROME_BIN=/path/to/chrome node scripts/visual-check.mjs
//
// ВАЖНО: зелёный результат означает только «вёрстка dist соответствует контракту в
// Chromium». Проверку окна WebView2 на Windows и UAC это НЕ заменяет (см. harness/vm-acceptance.md).

import http from 'node:http';
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

export const BROWSER_DISCLAIMER =
  'Проверено в Chromium/Chrome (headless), НЕ в WebView2: окно Tauri на Windows, UAC и системные диалоги здесь не проверяются.';

// Размеры окна из src-tauri/tauri.conf.json: основное 1280x820, минимальное 760x560.
export const VIEWPORTS = [
  { width: 1280, height: 820 },
  { width: 1024, height: 768 },
  { width: 960, height: 720 },
  { width: 760, height: 560 },
];

export const PANEL_SCREENSHOT_WIDTHS = [1280, 760];
export const TAB_SCREENSHOT_WIDTHS = [1280, 760];

// Только команды чтения/предпросмотра и безопасные локальные ответы диалогов.
// Ни одна кнопка из этого списка не меняет панель на диске, не запускает скрипты
// и не обращается к диспетчеру служб (SCM). Пусть мок и сам ничего не делает,
// но дополнительный белый список гарантирует, что и страница их не вызвала.
export const ALLOWED_IPC = new Set([
  'get_deck',
  'service_status',
  'journal_status',
  'get_runs',
  'preview_cron',
  'plugin:dialog|confirm',
  'plugin:dialog|open',
]);

export const TABS = [
  { label: 'Расписание', h1: 'Расписание', key: 'schedule' },
  { label: 'Журнал', h1: 'Журнал', key: 'journal' },
  { label: 'Настройки', h1: 'Настройки', key: 'settings' },
  { label: 'Справка', h1: 'Справка', key: 'help' },
];

// Ожидаемое число карточек в первой строке сетки .pads при columns = 4 в моке
// (правила .pads в deck.css: 4 колонки выше 760px и 2 колонки при max-width: 760px).
export function expectedPanelColumns(width) {
  return width <= 760 ? 2 : 4;
}

export function parseCliArgs(argv) {
  const out = {
    dist: path.join(REPO_ROOT, 'frontend/dist'),
    out: null,
    chrome: null,
  };
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    const next = () => {
      if (i + 1 >= argv.length) throw new Error(`Флаг ${arg} требует значения`);
      i += 1;
      return argv[i];
    };
    if (arg === '--dist') out.dist = path.resolve(next());
    else if (arg === '--out') out.out = path.resolve(next());
    else if (arg === '--chrome') out.chrome = next();
    else if (arg === '--help' || arg === '-h') out.help = true;
    else throw new Error(`Неизвестный аргумент: ${arg}`);
  }
  return out;
}

// Выбор бинаря браузера. Параметры exists и pathDirs вынесены наружу, чтобы
// unit-тесты проверяли приоритеты выбора без запуска браузера и без обращения к FS.
export function pickChromeBinary({
  env = process.env,
  exists = (p) => fs.existsSync(p) && fs.statSync(p).isFile(),
  pathDirs = (env.PATH || '').split(path.delimiter).filter(Boolean),
  platform = process.platform,
} = {}) {
  const joinDir = (dir, name) => {
    // Позволяем тестам подсовывать unix-строки на любой платформе.
    return dir.includes('/') || platform !== 'win32' ? `${dir.replace(/\/$/, '')}/${name}` : path.win32.join(dir, name);
  };
  const candidates = [];
  if (env.CHROME_BIN) candidates.push({ bin: env.CHROME_BIN, from: 'CHROME_BIN' });
  const names = ['google-chrome', 'google-chrome-stable', 'chromium', 'chromium-browser'];
  for (const name of names) {
    for (const dir of pathDirs) candidates.push({ bin: joinDir(dir, name), from: 'PATH' });
  }
  if (platform === 'win32') {
    for (const root of ['C:/Program Files/Google/Chrome/Application', 'C:/Program Files (x86)/Google/Chrome/Application', 'C:/Program Files (x86)/Microsoft/Edge/Application', 'C:/Program Files/Microsoft/Edge/Application']) {
      candidates.push({ bin: `${root}/chrome.exe`, from: 'system' });
    }
    candidates.push({ bin: 'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe', from: 'system' });
  }
  for (const item of candidates) {
    if (item.bin && exists(item.bin)) return item.bin;
  }
  if (env.CHROME_BIN) {
    throw new Error(`Браузер из CHROME_BIN не найден: ${env.CHROME_BIN}. Укажите существующий Chrome/Chromium.`);
  }
  return null;
}

export function readTauriCsp(configPath = path.join(REPO_ROOT, 'src-tauri/tauri.conf.json'), readFile = (p) => fs.readFileSync(p, 'utf8')) {
  try {
    const parsed = JSON.parse(readFile(configPath));
    const csp = parsed?.app?.security?.csp;
    return typeof csp === 'string' && csp.trim() ? csp : null;
  } catch {
    return null;
  }
}

// Чистая проверка измеренных фактов DOM (ничего не знает о браузере и диске).
// Возвращает список нарушений; пустой список = контракт выполнен.
export function checkContract(facts) {
  const problems = [];
  if (!facts || typeof facts !== 'object') return ['пустой снимок фактов DOM'];

  const tag = `${facts.kind || 'unknown'}${facts.width ? ` @${facts.width}x${facts.height}` : ''}`;

  if (facts.docScrollWidth > facts.width + 1) {
    problems.push(`${tag}: горизонтальная прокрутка окна: scrollWidth=${facts.docScrollWidth} при ширине окна ${facts.width}`);
  }
  if (!facts.deckVisible) {
    problems.push(`${tag}: корневой контейнер .deck не отображается или имеет нулевой размер`);
  }
  if (!facts.bodyFontFamily || !/Onest/i.test(facts.bodyFontFamily)) {
    problems.push(`${tag}: у body не применён шрифт Onest (получено "${facts.bodyFontFamily || ''}")`);
  }

  if (facts.kind === 'panel') {
    const expectedCols = expectedPanelColumns(facts.width);
    if (facts.h1Text !== 'Панель скриптов') {
      problems.push(`${tag}: заголовок панели "${facts.h1Text}", ожидалось "Панель скриптов"`);
    }
    if (facts.cardCount === 0) {
      problems.push(`${tag}: сетка панели пуста — карточки кнопок из get_deck не отрисовались`);
    }
    if (facts.firstRowCards !== expectedCols) {
      problems.push(`${tag}: в первой строке .pads ${facts.firstRowCards} карточек вместо ${expectedCols} (адаптивная сетка .pads)`);
    }
    if (facts.cardsOutsideViewport > 0) {
      problems.push(`${tag}: ${facts.cardsOutsideViewport} карточек .pad выходят за горизонтальные границы окна`);
    }
    if (!facts.logBoxPresent) {
      problems.push(`${tag}: на панели отсутствует блок последнего запуска .logBox`);
    } else {
      if (facts.logBoxDefaultMarginBottom !== '0px') {
        problems.push(`${tag}: одиночный .logBox без класса .spaced имеет margin-bottom ${facts.logBoxDefaultMarginBottom}, ожидался 0px`);
      }
      if (facts.logBoxSpacedMarginBottom !== '12px') {
        problems.push(`${tag}: правило .logBox.spaced не даёт margin-bottom: 12px (получено ${facts.logBoxSpacedMarginBottom}) — потерян отступ между несколькими запусками`);
      }
    }
  } else if (facts.kind === 'dialog') {
    if (!facts.dialogVisible) {
      problems.push(`${tag}: модальный диалог .dialog.buttonDialog не открыт или невидим`);
      return problems;
    }
    if (!facts.dialogFitsWidth) {
      problems.push(`${tag}: диалог выходит за ширину окна (left=${facts.dialogLeft}, right=${facts.dialogRight}, окно=${facts.width})`);
    }
    if (facts.dialogWidthRatio < 0.85 || facts.dialogWidthRatio > 0.99) {
      problems.push(`${tag}: неожиданная ширина диалога ${(facts.dialogWidthRatio * 100).toFixed(1)}vw (ожидалось 85–99% окна)`);
    }
    if (facts.formScrollWidth > facts.formClientWidth + 2) {
      problems.push(`${tag}: форма .buttonForm прокручивается по горизонтали (scrollWidth=${facts.formScrollWidth} > clientWidth=${facts.formClientWidth})`);
    }
    if (facts.fieldsOutsideDialog > 0) {
      problems.push(`${tag}: ${facts.fieldsOutsideDialog} полей ввода/выбора вылезают за правый или левый край диалога`);
    }
    if (facts.cronParentTag !== 'FORM') {
      problems.push(`${tag}: .cronField находится внутри <${facts.cronParentTag}>, а не прямым ребёнком <form class="buttonForm">`);
    }
    if (facts.cronInsidePair) {
      problems.push(`${tag}: .cronField попал внутрь .pair (колонка-половина) вместо отдельной карточки во всю ширину колонки`);
    }
    if (facts.cronPlaceholder !== '0 20 * * *') {
      problems.push(`${tag}: неожиданный placeholder у поля cron: "${facts.cronPlaceholder}"`);
    }
    if (!(facts.cronInputWidth > 0)) {
      problems.push(`${tag}: поле ввода cron невидимо или имеет нулевую ширину`);
    }
    if (facts.width > 960) {
      if (facts.cronDisplay !== 'grid') {
        problems.push(`${tag}: на ширине ${facts.width} (>960px) .cronField должен быть grid-карточкой, а имеет display=${facts.cronDisplay}`);
      }
      if (facts.cronInputWidth < 220 || facts.cronInputWidth > 300) {
        problems.push(`${tag}: на ширине ${facts.width} поле cronInput имеет ширину ${facts.cronInputWidth}px вместо колонки minmax(230px, 290px)`);
      }
    } else {
      if (facts.cronDisplay !== 'flex') {
        problems.push(`${tag}: на ширине ${facts.width} (<=960px, медиа-запрос) .cronField должен перестроиться в flex, а имеет display=${facts.cronDisplay}`);
      }
      const ratio = facts.cronFieldClientWidth > 0 ? facts.cronInputWidth / facts.cronFieldClientWidth : 0;
      if (ratio < 0.8 || ratio > 1) {
        problems.push(`${tag}: на ширине ${facts.width} поле cronInput не растянуто по ширине карточки cron (ширина ${facts.cronInputWidth}px при clientWidth карточки ${facts.cronFieldClientWidth}px)`);
      }
    }
    if (facts.paletteOverflow > 0) {
      problems.push(`${tag}: ${facts.paletteOverflow} кнопок палитры значков/цветов выходят за контейнер настроек .buttonSettings`);
    }
    if (!facts.actionsFitDialog) {
      problems.push(`${tag}: нижняя панель кнопок .actions («Отмена»/«Сохранить») обрезана или недоступна (в т.ч. на минимальной высоте окна 560px)`);
    }
  } else if (facts.kind === 'tab') {
    if (facts.h1Text !== facts.expectedH1) {
      problems.push(`${tag}: заголовок вкладки "${facts.h1Text}" вместо "${facts.expectedH1}"`);
    }
    if (!facts.surfaceFits) {
      problems.push(`${tag}: рабочая область .surface выходит за горизонтальные границы окна`);
    }
    if (facts.rowsOutside > 0) {
      problems.push(`${tag}: ${facts.rowsOutside} строк/карточек контента выходят за правый край рабочей области .surface`);
    }
    if (facts.key === 'journal' && facts.entryCount === 0) {
      problems.push(`${tag}: журнал пуст, хотя мок get_runs вернул 4 записи (не загрузились записи или не открылся журнал)`);
    }
    if (facts.key === 'schedule' && facts.scheduleCards === 0) {
      problems.push(`${tag}: на вкладке «Расписание» нет ни одной карточки .pref, хотя в моке есть кнопка с расписанием`);
    }
  } else {
    problems.push(`${tag}: неизвестный вид сценария "${facts.kind}"`);
  }

  if (Array.isArray(facts.jsErrors) && facts.jsErrors.length > 0) {
    problems.push(`${tag}: необработанные JS-ошибки в странице (${facts.jsErrors.length}): ${facts.jsErrors[0]}`);
  }
  return problems;
}

export function findDisallowedIpc(calls, allowed = ALLOWED_IPC) {
  if (!Array.isArray(calls)) return [];
  return [...new Set(calls.filter((cmd) => !allowed.has(cmd)))].sort();
}

// Строит синтетический мок IPC. Сам код внутри mockBridge не читает файлы и не
// имеет доступа к Tauri: он заменяет саму функцию моста __TAURI_INTERNALS__.invoke.
export function buildMockScript(deck) {
  const fixture = {
    deck,
    rows: [
      { id: 'run-001', buttonId: deck.buttons[0].id, buttonName: deck.buttons[0].name, shell: 'powershell', source: 'Расписание', startedAt: '2026-01-05T20:00:00Z', durationMs: 1420, exitCode: 0, cancelled: false, timedOut: false, error: null },
      { id: 'run-002', buttonId: deck.buttons[1].id, buttonName: deck.buttons[1].name, shell: 'cmd', source: 'Вручную', startedAt: '2026-01-05T19:45:00Z', durationMs: 3820, exitCode: 1, cancelled: false, timedOut: false, error: 'demo exit 1' },
      { id: 'run-003', buttonId: deck.buttons[2].id, buttonName: deck.buttons[2].name, shell: 'powershell', source: 'Вручную', startedAt: '2026-01-05T19:30:00Z', durationMs: 900, exitCode: null, cancelled: true, timedOut: false, error: null },
      { id: 'run-004', buttonId: deck.buttons[3].id, buttonName: deck.buttons[3].name, shell: 'powershell', source: 'Вручную', startedAt: '2026-01-05T19:15:00Z', durationMs: 640, exitCode: 0, cancelled: false, timedOut: false, error: null },
    ],
  };
  // Никаких реальных строк команд и вывода в скриншоты/логи не попадает: они синтетические.
  return `(${mockBridge.toString()})(${JSON.stringify(fixture)});`;
}

function mockBridge(fixture) {
  const calls = [];
  let callbackId = 1;
  const callbacks = new Map();
  const state = {
    deck: fixture.deck,
  };
  const status = () => ({ state: 'Running', installed: true, running: true, message: 'demo', name: 'ScriptDeck' });
  const jstatus = () => ({ password: true, legacy: false, unlocked: true, pending: 0, error: null });

  window.__visualIpcCalls = calls;
  window.__TAURI_INTERNALS__ = {
    transformCallback: (cb, once) => {
      const id = callbackId++;
      callbacks.set(id, cb || (() => {}));
      void once;
      return id;
    },
    unregisterCallback: (id) => { callbacks.delete(id); },
    convertFileSrc: (p) => String(p || ''),
    invoke: async (cmd, args) => {
      void args; // аргументы намеренно не сохраняем и никуда не печатаем
      calls.push(String(cmd));
      switch (String(cmd)) {
        case 'get_deck':
          return { deck: state.deck, recovered: false };
        case 'service_status':
          return status();
        case 'journal_status':
          return jstatus();
        case 'get_runs':
          return { rows: fixture.rows, skipped: 0, locked: false };
        case 'preview_cron':
          return [
            '2026-01-06T20:00:00.000Z',
            '2026-01-07T20:00:00.000Z',
            '2026-01-08T20:00:00.000Z',
            '2026-01-09T20:00:00.000Z',
            '2026-01-10T20:00:00.000Z',
          ];
        case 'plugin:dialog|confirm':
          return true;
        case 'plugin:dialog|open':
          return null;
        default:
          // Всё неразрешённое не выполняется, но фиксируется и в white-list проверке
          // (findDisallowedIpc), и здесь — тихо возвращаем безопасное значение, чтобы
          // страница не показывала лишнее исключение вместо нарушения контракта IPC.
          return null;
      }
    },
  };
}

export function mockDeck() {
  const names = ['Резервная копия', 'Сборка проекта', 'Синхронизация', 'Очистка temp', 'Проверка дисков', 'Обновление индекса', 'Снимок отчётов', 'Статус узлов'];
  return {
    version: 1,
    revision: 1,
    columns: 4,
    rows: 2,
    buttonSize: 100,
    buttons: names.map((name, i) => ({
      id: `btn-${i + 1}`,
      name,
      icon: i % 8,
      color: i % 8,
      shell: i % 2 === 0 ? 'powershell' : 'cmd',
      command: 'ui-visual-mock',
      workingDir: '.',
      timeoutSeconds: 300,
      confirm: false,
      cron: i === 0 ? '0 20 * * *' : null,
      enabled: true,
      elevated: false,
    })),
  };
}

// --- Браузерная инфраструктура (zero-dep CDP поверх глобального WebSocket Node 22) ---

const MIME = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'application/javascript; charset=utf-8',
  '.mjs': 'application/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
  '.ico': 'image/x-icon',
  '.woff': 'font/woff',
  '.woff2': 'font/woff2',
};

export function resolveStaticPath(distDir, requestUrl) {
  let pathname;
  try {
    pathname = decodeURIComponent(new URL(requestUrl, 'http://127.0.0.1').pathname);
  } catch {
    return null;
  }
  if (pathname === '/' || pathname === '') pathname = '/index.html';
  const root = path.resolve(distDir);
  const target = path.resolve(root, `.${pathname}`);
  const rel = path.relative(root, target);
  if (rel.startsWith('..') || path.isAbsolute(rel)) return null;
  if (!fs.existsSync(target) || !fs.statSync(target).isFile()) {
    // SPA fallback только для путей без расширения (и только внутри корня dist).
    if (!path.extname(pathname)) return path.join(root, 'index.html');
    return null;
  }
  return target;
}

export function startStaticServer(distDir, csp) {
  return new Promise((resolve, reject) => {
    const server = http.createServer((req, res) => {
      const file = resolveStaticPath(distDir, req.url || '/');
      if (!file || !fs.existsSync(file)) {
        res.writeHead(404, { 'Content-Type': 'text/plain; charset=utf-8' });
        res.end('Not found');
        return;
      }
      const ext = path.extname(file).toLowerCase();
      const headers = {
        'Content-Type': MIME[ext] || 'application/octet-stream',
        'Cache-Control': 'no-store',
      };
      if (ext === '.html' && csp) headers['Content-Security-Policy'] = csp;
      res.writeHead(200, headers);
      fs.createReadStream(file).pipe(res);
    });
    server.on('error', reject);
    server.listen(0, '127.0.0.1', () => {
      const address = server.address();
      resolve({ server, origin: `http://127.0.0.1:${address.port}` });
    });
  });
}

export function extractDevtoolsWs(line) {
  const match = /DevTools listening on (ws:\/\/\S+)/.exec(line || '');
  return match ? match[1] : null;
}

function launchBrowser(bin, userDataDir) {
  return new Promise((resolve, reject) => {
    const args = [
      '--headless=new',
      '--no-sandbox',
      '--disable-setuid-sandbox',
      '--disable-dev-shm-usage',
      '--disable-gpu',
      '--hide-scrollbars',
      '--mute-audio',
      '--no-first-run',
      '--no-default-browser-check',
      '--disable-background-networking',
      '--disable-component-update',
      '--disable-default-apps',
      '--disable-extensions',
      '--disable-sync',
      '--metrics-recording-only',
      '--disable-background-timer-throttling',
      '--disable-renderer-backgrounding',
      '--force-color-profile=srgb',
      '--remote-debugging-port=0',
      `--user-data-dir=${userDataDir}`,
      '--window-size=1280,820',
      'about:blank',
    ];
    const child = spawn(bin, args, {
      stdio: ['ignore', 'pipe', 'pipe'],
      detached: process.platform !== 'win32',
      windowsHide: true,
      env: { ...process.env, TZ: 'UTC' },
    });
    let stderr = '';
    let settled = false;
    const timer = setTimeout(() => {
      if (!settled) {
        settled = true;
        killTree(child);
        reject(new Error(`Браузер не открыл DevTools за 30 с. Вывод stderr: ${stderr.slice(-800)}`));
      }
    }, 30000);
    child.stderr.on('data', (chunk) => {
      stderr += String(chunk);
      const wsUrl = extractDevtoolsWs(stderr);
      if (wsUrl && !settled) {
        settled = true;
        clearTimeout(timer);
        resolve({ child, wsUrl });
      }
    });
    child.on('error', (err) => {
      if (!settled) {
        settled = true;
        clearTimeout(timer);
        reject(err);
      }
    });
    child.on('exit', (code) => {
      if (!settled) {
        settled = true;
        clearTimeout(timer);
        reject(new Error(`Браузер завершился раньше времени (код ${code}). stderr: ${stderr.slice(-800)}`));
      }
    });
  });
}

function killTree(child) {
  if (!child || child.exitCode !== null || child.signalCode) return;
  try {
    if (process.platform !== 'win32') process.kill(-child.pid, 'SIGKILL');
    else child.kill('SIGKILL');
  } catch {
    try { child.kill('SIGKILL'); } catch { /* процесс уже завершился */ }
  }
}

function createCdp(wsUrl) {
  return new Promise((resolve, reject) => {
    const ws = new WebSocket(wsUrl);
    let nextId = 1;
    const pending = new Map();
    const listeners = new Set();
    const timer = setTimeout(() => reject(new Error('Таймаут подключения к WebSocket DevTools (15 с)')), 15000);

    ws.addEventListener('open', () => {
      clearTimeout(timer);
      resolve({
        send(method, params = {}, sessionId) {
          return new Promise((res, rej) => {
            const id = nextId++;
            const pTimer = setTimeout(() => {
              pending.delete(id);
              rej(new Error(`CDP ${method} не ответил за 30 с`));
            }, 30000);
            pending.set(id, { res, rej, pTimer });
            ws.send(JSON.stringify(sessionId ? { id, method, params, sessionId } : { id, method, params }));
          });
        },
        on(fn) { listeners.add(fn); },
        close() { try { ws.close(); } catch { /* уже закрыт */ } },
      });
    });
    ws.addEventListener('message', (ev) => {
      let msg;
      try {
        msg = JSON.parse(typeof ev.data === 'string' ? ev.data : String(ev.data));
      } catch {
        return;
      }
      if (msg.id && pending.has(msg.id)) {
        const entry = pending.get(msg.id);
        pending.delete(msg.id);
        clearTimeout(entry.pTimer);
        if (msg.error) entry.rej(new Error(`CDP ошибка: ${msg.error.message || JSON.stringify(msg.error)}`));
        else entry.res(msg.result);
      } else if (msg.method) {
        for (const fn of listeners) fn(msg);
      }
    });
    ws.addEventListener('error', () => {
      clearTimeout(timer);
      for (const [, entry] of pending) {
        clearTimeout(entry.pTimer);
        entry.rej(new Error('Соединение CDP закрыто с ошибкой'));
      }
      pending.clear();
      reject(new Error('Ошибка WebSocket CDP'));
    });
    ws.addEventListener('close', () => {
      for (const [, entry] of pending) {
        clearTimeout(entry.pTimer);
        entry.rej(new Error('Соединение CDP закрыто'));
      }
      pending.clear();
    });
  });
}

async function evaluate(cdp, sessionId, expression, awaitPromise = false) {
  const result = await cdp.send('Runtime.evaluate', {
    expression,
    returnByValue: true,
    awaitPromise,
  }, sessionId);
  if (result.exceptionDetails) {
    const text = result.exceptionDetails.exception?.description || result.exceptionDetails.text || 'ошибка evaluate';
    throw new Error(`Ошибка выполнения JS в странице: ${String(text).slice(0, 400)}`);
  }
  return result.result ? result.result.value : undefined;
}

async function waitFor(cdp, sessionId, expression, timeoutMs = 10000, label = '') {
  const deadline = Date.now() + timeoutMs;
  for (;;) {
    try {
      const ok = await evaluate(cdp, sessionId, `Boolean(${expression})`);
      if (ok) return;
    } catch { /* страница может ещё выполнять навигацию */ }
    if (Date.now() > deadline) throw new Error(`Таймаут ожидания DOM: ${label || expression}`);
    await new Promise((r) => setTimeout(r, 80));
  }
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// Измерители DOM: они возвращают ТОЛЬКО размеры, флаги и агрегаты — никогда
// не читают .value у textarea команды и не возвращают текст команд/вывода.
const DOM_MEASURE = {
  common: `(() => {
    const deck = document.querySelector('.deck');
    const dr = deck ? deck.getBoundingClientRect() : null;
    return {
      width: window.innerWidth,
      height: window.innerHeight,
      docScrollWidth: document.documentElement.scrollWidth,
      deckVisible: Boolean(deck && dr && dr.width > 0 && dr.height > 0 && getComputedStyle(deck).display !== 'none'),
      bodyFontFamily: getComputedStyle(document.body).fontFamily,
      h1Text: (document.querySelector('.topline h1') || document.querySelector('h1'))?.textContent?.trim() || ''
    };
  })()`,
  panel: `(() => {
    const pads = document.querySelector('.pads');
    const cards = pads ? Array.from(pads.querySelectorAll('.pad')) : [];
    const firstTop = cards.length ? cards[0].getBoundingClientRect().top : 0;
    const firstRowCards = cards.filter(c => Math.abs(c.getBoundingClientRect().top - firstTop) < 2).length;
    const cardsOutsideViewport = cards.filter(c => {
      const r = c.getBoundingClientRect();
      return r.left < -1 || r.right > window.innerWidth + 1;
    }).length;
    const box = document.querySelector('.logBox');
    let logBoxDefaultMarginBottom = null;
    let logBoxSpacedMarginBottom = null;
    if (box) {
      logBoxDefaultMarginBottom = getComputedStyle(box).marginBottom;
      box.classList.add('spaced');
      logBoxSpacedMarginBottom = getComputedStyle(box).marginBottom;
      box.classList.remove('spaced');
    }
    return { cardCount: cards.length, firstRowCards, cardsOutsideViewport, logBoxPresent: Boolean(box), logBoxDefaultMarginBottom, logBoxSpacedMarginBottom };
  })()`,
  dialog: `(() => {
    const dialog = document.querySelector('.dialog.buttonDialog');
    if (!dialog) return { dialogVisible: false };
    const dr = dialog.getBoundingClientRect();
    const form = dialog.querySelector('.buttonForm');
    const fr = form ? form.getBoundingClientRect() : dr;
    const cronField = dialog.querySelector('.cronField');
    const cronInput = dialog.querySelector('.cronInput');
    const cronFieldStyle = cronField ? getComputedStyle(cronField) : null;
    const fields = Array.from(dialog.querySelectorAll('input:not([type=checkbox]):not([type=radio]):not([type=hidden]), select, textarea'));
    const fieldsOutsideDialog = fields.filter(el => {
      const r = el.getBoundingClientRect();
      if (r.width === 0 || r.height === 0) return false;
      return r.right > Math.min(dr.right, window.innerWidth) + 2 || r.left < Math.max(dr.left, 0) - 2;
    }).length;
    const settings = dialog.querySelector('.buttonSettings');
    const sr = settings ? settings.getBoundingClientRect() : dr;
    const paletteOverflow = Array.from(dialog.querySelectorAll('.palette button')).filter(el => {
      const r = el.getBoundingClientRect();
      return r.width > 0 && r.right > sr.right + 2;
    }).length;
    const actions = form ? form.querySelector('.actions') : null;
    if (form && form.scrollHeight > form.clientHeight) form.scrollTop = form.scrollHeight;
    let actionsFitDialog = false;
    if (actions) {
      const ar = actions.getBoundingClientRect();
      const visibleBtns = Array.from(actions.querySelectorAll('button')).filter(b => {
        const br = b.getBoundingClientRect();
        return br.width >= 30 && br.right <= ar.right + 1;
      });
      actionsFitDialog = ar.width > 0 && ar.left >= dr.left - 2 && ar.right <= dr.right + 2 && ar.bottom <= dr.bottom + 2 && visibleBtns.length >= 2;
    }
    return {
      dialogVisible: dr.width > 0 && dr.height > 0 && getComputedStyle(dialog).display !== 'none',
      dialogFitsWidth: dr.left >= -1 && dr.right <= window.innerWidth + 1,
      dialogLeft: Math.round(dr.left * 10) / 10,
      dialogRight: Math.round(dr.right * 10) / 10,
      dialogWidthRatio: dr.width / window.innerWidth,
      formScrollWidth: form ? form.scrollWidth : 0,
      formClientWidth: form ? form.clientWidth : 0,
      fieldsOutsideDialog,
      cronParentTag: cronField && cronField.parentElement ? cronField.parentElement.tagName : '',
      cronInsidePair: Boolean(cronField && cronField.closest('.pair')),
      cronDisplay: cronFieldStyle ? cronFieldStyle.display : '',
      cronPlaceholder: cronInput ? cronInput.getAttribute('placeholder') || '' : '',
      cronInputWidth: cronInput ? Math.round(cronInput.getBoundingClientRect().width * 10) / 10 : 0,
      cronFieldClientWidth: cronField ? cronField.clientWidth : 0,
      paletteOverflow,
      actionsFitDialog
    };
  })()`,
  tab: `(() => {
    const surface = document.querySelector('.surface');
    const sr = surface ? surface.getBoundingClientRect() : { left: 0, right: window.innerWidth };
    const selectors = '.entry:not(.headings), .pref, .journalCard, .journalGate';
    const items = Array.from(document.querySelectorAll(selectors));
    const rowsOutside = items.filter(el => {
      const r = el.getBoundingClientRect();
      if (r.width === 0 || r.height === 0) return false;
      return r.right > Math.min(sr.right, window.innerWidth) + 2;
    }).length;
    return {
      surfaceFits: !surface || (sr.left >= -1 && sr.right <= window.innerWidth + 1),
      rowsOutside,
      entryCount: document.querySelectorAll('.entry:not(.headings)').length,
      scheduleCards: document.querySelectorAll('.pref').length
    };
  })()`,
};

async function takeScreenshot(cdp, sessionId, outDir, name, saved) {
  if (!outDir) return;
  fs.mkdirSync(outDir, { recursive: true });
  const shot = await cdp.send('Page.captureScreenshot', { format: 'png', fromSurface: true, captureBeyondViewport: false }, sessionId);
  fs.writeFileSync(path.join(outDir, `${name}.png`), Buffer.from(shot.data, 'base64'));
  saved.push(`${name}.png`);
}

export async function runVisualCheck({ distDir, outDir = null, chromeBin, csp = readTauriCsp() } = {}) {
  const dist = distDir || path.join(REPO_ROOT, 'frontend/dist');
  if (!fs.existsSync(path.join(dist, 'index.html'))) {
    throw new Error(`Не найден ${path.join(dist, 'index.html')}. Сначала выполните npm run build в каталоге frontend/`);
  }
  const browserBin = chromeBin || pickChromeBinary();
  if (!browserBin) {
    throw new Error('Не найден Chrome/Chromium. Установите chromium/google-chrome или передайте путь в переменной окружения CHROME_BIN (внешние npm-пакеты для скрипта не нужны).');
  }

  const tempRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'scriptdeck-visual-'));
  const userDataDir = path.join(tempRoot, 'profile');
  const ownOut = outDir ? path.resolve(outDir) : null;
  const { server, origin } = await startStaticServer(dist, csp);
  let browser = null;
  let cdp = null;
  const results = [];
  const screenshots = [];
  const startedAt = new Date().toISOString();

  try {
    browser = await launchBrowser(browserBin, userDataDir);
    cdp = await createCdp(browser.wsUrl);
    const { targetId } = await cdp.send('Target.createTarget', { url: 'about:blank' });
    const { sessionId } = await cdp.send('Target.attachToTarget', { targetId, flatten: true });
    await cdp.send('Page.enable', {}, sessionId);
    await cdp.send('Runtime.enable', {}, sessionId);
    await cdp.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: 'reduce' }] }, sessionId);

    const pageErrors = [];
    cdp.on((msg) => {
      if (msg.sessionId !== sessionId) return;
      if (msg.method === 'Runtime.exceptionThrown') {
        const d = msg.params?.exceptionDetails || {};
        const label = d.exception?.description || d.text || 'JS exception';
        pageErrors.push(String(label).split('\n')[0].slice(0, 200));
      }
    });

    const setViewport = async (vp) => {
      await cdp.send('Emulation.setDeviceMetricsOverride', {
        width: vp.width,
        height: vp.height,
        deviceScaleFactor: 1,
        mobile: false,
      }, sessionId);
    };

    await setViewport(VIEWPORTS[0]);
    await cdp.send('Page.addScriptToEvaluateOnNewDocument', { source: buildMockScript(mockDeck()) }, sessionId);
    await cdp.send('Page.navigate', { url: `${origin}/` }, sessionId);
    await waitFor(cdp, sessionId, `document.querySelectorAll('.deck .pads .pad').length >= 8`, 15000, 'сетка .pads с 8 карточками мока');
    await evaluate(cdp, sessionId, `document.fonts.ready.then(() => true)`, true);
    await sleep(300);

    const record = (facts) => {
      const cleanFacts = { ...facts, jsErrors: pageErrors.splice(0, pageErrors.length) };
      const problems = checkContract(cleanFacts);
      results.push({
        scenario: cleanFacts.kind,
        width: cleanFacts.width,
        height: cleanFacts.height,
        verdict: problems.length ? 'FAIL' : 'PASS',
        problems,
        facts: cleanFacts,
      });
      return problems;
    };

    // 1. Основная панель на 4 ширинах, включая минимальную 760px.
    for (const vp of VIEWPORTS) {
      await setViewport(vp);
      await evaluate(cdp, sessionId, `window.scrollTo(0, 0)`);
      await sleep(180);
      const common = await evaluate(cdp, sessionId, DOM_MEASURE.common);
      const panel = await evaluate(cdp, sessionId, DOM_MEASURE.panel);
      record({ ...common, ...panel, kind: 'panel' });
      if (PANEL_SCREENSHOT_WIDTHS.includes(vp.width)) {
        await takeScreenshot(cdp, sessionId, ownOut, `panel-${vp.width}x${vp.height}`, screenshots);
      }
    }

    // 2. Диалог «Новая кнопка» на 4 ширинах (там больше всего ловушек с grid/flex и полем cron).
    await setViewport(VIEWPORTS[0]);
    await sleep(120);
    await evaluate(cdp, sessionId, `document.querySelector('.topline .control.gold').click()`);
    await waitFor(cdp, sessionId, `document.querySelector('.buttonDialog .cronInput')`, 8000, 'диалог «Новая кнопка» и поле cron');
    await waitFor(cdp, sessionId, `document.querySelector('.buttonDialog .cronInput')?.classList.contains('valid')`, 6000, 'предпросмотр cron пометил поле валидным');

    for (const vp of VIEWPORTS) {
      await setViewport(vp);
      await sleep(220);
      await takeScreenshot(cdp, sessionId, ownOut, `dialog-${vp.width}x${vp.height}`, screenshots);
      const common = await evaluate(cdp, sessionId, DOM_MEASURE.common);
      const dialogFacts = await evaluate(cdp, sessionId, DOM_MEASURE.dialog);
      record({ ...common, ...dialogFacts, kind: 'dialog' });
    }

    // Закрываем диалог штатной кнопкой «Отмена» (без сохранения и без IPC записи).
    await evaluate(cdp, sessionId, `Array.from(document.querySelectorAll('.buttonDialog .actions button')).find(b => b.textContent.trim() === 'Отмена')?.click()`);
    await waitFor(cdp, sessionId, `!document.querySelector('.buttonDialog')`, 5000, 'закрытие диалога по кнопке «Отмена»');

    // 3. Остальные вкладки («Расписание», «Журнал», «Настройки», «Справка»).
    for (const tab of TABS) {
      for (const width of [...new Set(TAB_SCREENSHOT_WIDTHS)]) {
        const vp = VIEWPORTS.find((v) => v.width === width) || VIEWPORTS[0];
        await setViewport(vp);
        await sleep(120);
        await evaluate(cdp, sessionId, `(() => {
          const link = Array.from(document.querySelectorAll('.railLink')).find(el => el.textContent.trim() === ${JSON.stringify(tab.label)});
          if (!link) return;
          const rail = link.closest('.rail');
          if (rail && getComputedStyle(rail).display === 'none') {
            const hamb = document.querySelector('.hamb');
            if (hamb) hamb.click();
          }
          link.click();
        })()`);
        await waitFor(cdp, sessionId, `(document.querySelector('.topline h1')?.textContent || '').trim() === ${JSON.stringify(tab.h1)}`, 5000, `вкладка «${tab.h1}»`);
        await sleep(tab.key === 'journal' ? 400 : 220);
        const common = await evaluate(cdp, sessionId, DOM_MEASURE.common);
        const tabFacts = await evaluate(cdp, sessionId, DOM_MEASURE.tab);
        record({ ...common, ...tabFacts, kind: 'tab', key: tab.key, expectedH1: tab.h1 });
        await takeScreenshot(cdp, sessionId, ownOut, `tab-${tab.key}-${vp.width}x${vp.height}`, screenshots);
      }
    }

    // Белый список IPC: убеждаемся, что ни один шаг сценария не попытался запустить кнопку,
    // поставить/удалить службу или записать deck.json.
    const calledIpc = await evaluate(cdp, sessionId, `window.__visualIpcCalls || []`);
    const disallowed = findDisallowedIpc(calledIpc);
    if (disallowed.length) {
      results.push({
        scenario: 'ipc-safety',
        width: 0,
        height: 0,
        verdict: 'FAIL',
        problems: [`Сценарий визуального осмотра вызвал запрещённые или неожиданные IPC-команды: ${disallowed.join(', ')}`],
        facts: { calledCommandsCount: calledIpc.length },
      });
    } else {
      results.push({
        scenario: 'ipc-safety',
        width: 0,
        height: 0,
        verdict: 'PASS',
        problems: [],
        facts: { calledCommandsCount: calledIpc.length, distinctCommandsCount: new Set(calledIpc).size },
      });
    }
  } finally {
    if (cdp) cdp.close();
    if (browser) killTree(browser.child);
    server.close();
    try { fs.rmSync(tempRoot, { recursive: true, force: true, maxRetries: 5 }); } catch { /* Windows может держать файл мгновение */ }
  }

  const failed = results.filter((r) => r.verdict === 'FAIL');
  const report = {
    disclaimer: BROWSER_DISCLAIMER,
    browserKind: 'Chromium/Chrome (CDP headless), не WebView2',
    startedAt,
    finishedAt: new Date().toISOString(),
    passed: results.length - failed.length,
    failed: failed.length,
    verdict: failed.length ? 'FAIL' : 'PASS',
    screenshotsDir: ownOut || null,
    screenshots,
    results,
  };
  return report;
}

export async function main(argv = process.argv.slice(2)) {
  const opts = parseCliArgs(argv);
  if (opts.help) {
    console.log('Использование: node scripts/visual-check.mjs [--dist <frontend/dist>] [--out <папка PNG/JSON>] [--chrome <путь Chrome/Chromium>]');
    return 0;
  }
  const outDir = opts.out || fs.mkdtempSync(path.join(os.tmpdir(), 'scriptdeck-visual-'));
  const report = await runVisualCheck({ distDir: opts.dist, outDir, chromeBin: opts.chrome });
  fs.mkdirSync(outDir, { recursive: true });
  fs.writeFileSync(path.join(outDir, 'visual-report.json'), JSON.stringify(report, null, 2), 'utf8');

  for (const item of report.results) {
    const label = item.width ? `${item.scenario} ${item.width}x${item.height}` : item.scenario;
    console.log(`${item.verdict}  ${label}`);
    for (const p of item.problems) console.log(`      - ${p}`);
  }
  console.log(`Итог: ${report.verdict} (PASS ${report.passed}, FAIL ${report.failed}). Папка результатов: ${outDir}`);
  console.log(BROWSER_DISCLAIMER);
  return report.verdict === 'PASS' ? 0 : 1;
}

const isMain = process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href;
if (isMain) {
  main().then(
    (code) => process.exit(code),
    (err) => {
      console.error(`visual-check упал: ${err && err.message ? err.message : String(err)}`);
      console.error(BROWSER_DISCLAIMER);
      process.exit(1);
    },
  );
}
