import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const ROOT_DIR = path.resolve(__dirname, '..');
const HTML_PATH = path.join(ROOT_DIR, 'ui', 'index.html');

// --- Lightweight Zero-Dependency DOM Shim ---
const VOID_TAGS = new Set(['input', 'img', 'br', 'hr', 'meta', 'link']);
const HTML_ESC = { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' };
const escHtml = (s) => String(s).replace(/[&<>]/g, (c) => HTML_ESC[c]);
const escAttr = (s) => String(s).replace(/[&<>"]/g, (c) => HTML_ESC[c]);

class TextNode {
  constructor(data) {
    this.nodeType = 3;
    this.nodeValue = String(data ?? '');
    this.parentNode = null;
  }
  get textContent() {
    return this.nodeValue;
  }
  set textContent(v) {
    this.nodeValue = String(v ?? '');
  }
  get outerHTML() {
    return escHtml(this.nodeValue);
  }
}

class ClassList {
  constructor(el) {
    this._el = el;
  }
  _tokens() {
    const raw = this._el._attrs.get('class') || '';
    return raw ? raw.trim().split(/\s+/).filter(Boolean) : [];
  }
  _save(tokens) {
    if (tokens.length) {
      this._el._attrs.set('class', tokens.join(' '));
    } else {
      this._el._attrs.delete('class');
    }
  }
  contains(token) {
    return this._tokens().includes(token);
  }
  add(...tokens) {
    const list = this._tokens();
    for (const t of tokens) {
      if (t && !list.includes(t)) list.push(t);
    }
    this._save(list);
  }
  remove(...tokens) {
    const removeSet = new Set(tokens);
    this._save(this._tokens().filter((t) => !removeSet.has(t)));
  }
  toggle(token, force) {
    const has = this.contains(token);
    const shouldAdd = force === undefined ? !has : Boolean(force);
    if (shouldAdd && !has) {
      this.add(token);
    } else if (!shouldAdd && has) {
      this.remove(token);
    }
    return shouldAdd;
  }
  toString() {
    return this._tokens().join(' ');
  }
}

class StyleDeclaration {
  constructor() {
    this._props = new Map();
  }
  setProperty(name, value) {
    if (value === null || value === undefined || value === '') {
      this._props.delete(String(name));
    } else {
      this._props.set(String(name), String(value));
    }
  }
  getPropertyValue(name) {
    return this._props.get(String(name)) || '';
  }
  removeProperty(name) {
    const prev = this.getPropertyValue(name);
    this._props.delete(String(name));
    return prev;
  }
  toString() {
    const parts = [];
    for (const [k, v] of this._props.entries()) {
      parts.push(`${k}: ${v}`);
    }
    return parts.join('; ');
  }
}

function parseCompoundSelector(part) {
  const cond = { tag: null, id: null, classes: [], attrs: [] };
  let rest = part.trim();
  if (!rest) return null;

  const tagMatch = rest.match(/^([a-zA-Z0-9_-]+)/);
  if (tagMatch) {
    cond.tag = tagMatch[1].toLowerCase();
    rest = rest.slice(tagMatch[0].length);
  }

  while (rest.length > 0) {
    if (rest[0] === '#') {
      const m = rest.match(/^#([a-zA-Z0-9_-]+)/);
      if (!m) throw new Error(`Unsupported selector: ${part}`);
      cond.id = m[1];
      rest = rest.slice(m[0].length);
    } else if (rest[0] === '.') {
      const m = rest.match(/^\.([a-zA-Z0-9_-]+)/);
      if (!m) throw new Error(`Unsupported selector: ${part}`);
      cond.classes.push(m[1]);
      rest = rest.slice(m[0].length);
    } else if (rest[0] === '[') {
      const m = rest.match(/^\[([a-zA-Z0-9_:-]+)(?:=(?:"([^"]*)"|'([^']*)'|([^\]]*)))?\]/);
      if (!m) throw new Error(`Unsupported selector: ${part}`);
      const attrVal = m[2] !== undefined ? m[2] : (m[3] !== undefined ? m[3] : m[4]);
      cond.attrs.push({ name: m[1], value: attrVal });
      rest = rest.slice(m[0].length);
    } else {
      throw new Error(`Unsupported selector token in: ${part}`);
    }
  }
  return cond;
}

function matchesCompound(el, cond) {
  if (!el || el.nodeType !== 1 || !cond) return false;
  if (cond.tag && el.localName !== cond.tag) return false;
  if (cond.id && el.getAttribute('id') !== cond.id) return false;
  for (const cls of cond.classes) {
    if (!el.classList.contains(cls)) return false;
  }
  for (const attr of cond.attrs) {
    if (!el.hasAttribute(attr.name)) return false;
    if (attr.value !== undefined && el.getAttribute(attr.name) !== attr.value) return false;
  }
  return true;
}

function matchesComplexSelector(el, complexTokens, root) {
  let idx = complexTokens.length - 1;
  if (!matchesCompound(el, complexTokens[idx].cond)) return false;
  let cur = el;
  while (idx > 0) {
    const combinator = complexTokens[idx].combinator;
    const prevCond = complexTokens[idx - 1].cond;
    if (combinator === '>') {
      cur = cur.parentNode;
      if (!cur || cur === root.parentNode || !matchesCompound(cur, prevCond)) return false;
    } else {
      let ancestor = cur.parentNode;
      let matched = false;
      while (ancestor && ancestor !== root.parentNode) {
        if (matchesCompound(ancestor, prevCond)) {
          cur = ancestor;
          matched = true;
          break;
        }
        ancestor = ancestor.parentNode;
      }
      if (!matched) return false;
    }
    idx -= 1;
  }
  return true;
}

function compileSelector(selector) {
  const splitTopLevel = (str, sepChar) => {
    const out = [];
    let cur = '';
    let bracket = 0;
    let quote = null;
    for (let i = 0; i < str.length; i += 1) {
      const ch = str[i];
      if (quote) {
        cur += ch;
        if (ch === quote) quote = null;
        continue;
      }
      if (ch === '"' || ch === "'") {
        quote = ch;
        cur += ch;
      } else if (ch === '[') {
        bracket += 1;
        cur += ch;
      } else if (ch === ']') {
        bracket = Math.max(0, bracket - 1);
        cur += ch;
      } else if (bracket === 0 && ch === sepChar) {
        out.push(cur);
        cur = '';
      } else {
        cur += ch;
      }
    }
    out.push(cur);
    return out;
  };

  return splitTopLevel(selector, ',').map((group) => {
    const tokens = [];
    const s = group.trim();
    let cur = '';
    let bracket = 0;
    let quote = null;
    let pendingCombinator = null;

    const flush = () => {
      const trimmed = cur.trim();
      cur = '';
      if (!trimmed) return;
      tokens.push({ combinator: pendingCombinator || ' ', cond: parseCompoundSelector(trimmed) });
      pendingCombinator = null;
    };

    for (let i = 0; i < s.length; i += 1) {
      const ch = s[i];
      if (quote) {
        cur += ch;
        if (ch === quote) quote = null;
        continue;
      }
      if (ch === '"' || ch === "'") {
        quote = ch;
        cur += ch;
      } else if (ch === '[') {
        bracket += 1;
        cur += ch;
      } else if (ch === ']') {
        bracket = Math.max(0, bracket - 1);
        cur += ch;
      } else if (bracket === 0 && ch === '>') {
        flush();
        pendingCombinator = '>';
      } else if (bracket === 0 && /\s/.test(ch)) {
        flush();
      } else {
        cur += ch;
      }
    }
    flush();
    return tokens;
  });
}

class ElementNode {
  constructor(tag, namespaceURI = null, ownerDocument = null) {
    this.nodeType = 1;
    this.namespaceURI = namespaceURI;
    this.localName = String(tag).toLowerCase();
    this.tagName = namespaceURI ? String(tag) : String(tag).toUpperCase();
    this.ownerDocument = ownerDocument;
    this.parentNode = null;
    this.childNodes = [];
    this._attrs = new Map();
    this._listeners = new Map();
    this.classList = new ClassList(this);
    this.style = new StyleDeclaration();
    this.scrollTop = 0;
    this.checked = false;
    this.disabled = false;
  }
  get firstChild() {
    return this.childNodes[0] || null;
  }
  get firstElementChild() {
    return this.childNodes.find((c) => c.nodeType === 1) || null;
  }
  get children() {
    return this.childNodes.filter((c) => c.nodeType === 1);
  }
  setAttribute(name, value) {
    const key = String(name);
    const str = String(value);
    this._attrs.set(key, str);
    if (key === 'disabled') this.disabled = true;
    if (key === 'checked') this.checked = true;
  }
  getAttribute(name) {
    const val = this._attrs.get(String(name));
    return val === undefined ? null : val;
  }
  hasAttribute(name) {
    return this._attrs.has(String(name));
  }
  removeAttribute(name) {
    const key = String(name);
    this._attrs.delete(key);
    if (key === 'disabled') this.disabled = false;
    if (key === 'checked') this.checked = false;
  }
  appendChild(child) {
    if (child.parentNode) {
      child.parentNode.removeChild(child);
    }
    child.parentNode = this;
    this.childNodes.push(child);
    return child;
  }
  removeChild(child) {
    const idx = this.childNodes.indexOf(child);
    if (idx === -1) throw new Error('Child not found');
    this.childNodes.splice(idx, 1);
    child.parentNode = null;
    return child;
  }
  replaceChildren(...nodes) {
    for (const old of this.childNodes) {
      old.parentNode = null;
    }
    this.childNodes = [];
    for (const n of nodes) {
      if (typeof n === 'string') {
        this.appendChild(new TextNode(n));
      } else if (n) {
        this.appendChild(n);
      }
    }
  }
  addEventListener(type, fn) {
    const key = String(type).toLowerCase();
    if (!this._listeners.has(key)) this._listeners.set(key, new Set());
    this._listeners.get(key).add(fn);
  }
  removeEventListener(type, fn) {
    const set = this._listeners.get(String(type).toLowerCase());
    if (set) set.delete(fn);
  }
  dispatchEvent(event) {
    const ev = typeof event === 'string' ? { type: event } : { ...event };
    const type = String(ev.type).toLowerCase();
    let stopped = false;
    let defaultPrevented = false;
    ev.target = ev.target || this;
    ev.preventDefault = ev.preventDefault || (() => { defaultPrevented = true; });
    ev.stopPropagation = ev.stopPropagation || (() => { stopped = true; });
    Object.defineProperty(ev, 'defaultPrevented', { get: () => defaultPrevented, configurable: true });

    let cur = this;
    while (cur) {
      ev.currentTarget = cur;
      const set = cur._listeners && cur._listeners.get(type);
      if (set) {
        for (const fn of [...set]) {
          fn.call(cur, ev);
        }
      }
      if (stopped || ev.bubbles === false) break;
      cur = cur.parentNode;
    }
    return !defaultPrevented;
  }
  click() {
    if (this.disabled) return;
    if (this.localName === 'input' && this.getAttribute('type') === 'checkbox') {
      this.checked = !this.checked;
      if (this.checked) this._attrs.set('checked', '');
      else this._attrs.delete('checked');
      this.dispatchEvent({ type: 'click', bubbles: true });
      this.dispatchEvent({ type: 'change', bubbles: true });
      return;
    }
    this.dispatchEvent({ type: 'click', bubbles: true });
  }
  focus() {
    if (this.ownerDocument) {
      this.ownerDocument.activeElement = this;
    }
  }
  getBoundingClientRect() {
    if (this.classList.contains('folded') || this.style.getPropertyValue('max-height') === '52px') {
      return { top: 0, left: 0, width: 340, height: 52, right: 340, bottom: 52 };
    }
    if (this.classList.contains('note')) {
      return { top: 0, left: 0, width: 340, height: 240, right: 340, bottom: 240 };
    }
    return { top: 0, left: 0, width: 0, height: 0, right: 0, bottom: 0 };
  }
  get textContent() {
    return this.childNodes.map((c) => c.textContent).join('');
  }
  get outerHTML() {
    const tag = this.localName;
    const attrs = [];
    for (const [k, v] of this._attrs.entries()) {
      attrs.push(v === '' ? k : `${k}="${escAttr(v)}"`);
    }
    const styleStr = this.style.toString();
    if (styleStr) {
      attrs.push(`style="${escAttr(styleStr)}"`);
    }
    const open = attrs.length ? `<${tag} ${attrs.join(' ')}>` : `<${tag}>`;
    if (VOID_TAGS.has(tag)) return open;
    const inner = this.childNodes.map((c) => c.outerHTML).join('');
    return `${open}${inner}</${tag}>`;
  }
  querySelectorAll(selector) {
    const compiled = compileSelector(selector);
    const out = [];
    const walk = (node) => {
      for (const child of node.childNodes) {
        if (child.nodeType === 1) {
          if (compiled.some((group) => matchesComplexSelector(child, group, this))) {
            out.push(child);
          }
          walk(child);
        }
      }
    };
    walk(this);
    return out;
  }
  querySelector(selector) {
    return this.querySelectorAll(selector)[0] || null;
  }
}

function createDomEnvironment() {
  const docListeners = new Map();
  const winListeners = new Map();

  const document = {
    activeElement: null,
    documentElement: null,
    body: null,
    createElement(tag) {
      return new ElementNode(tag, null, document);
    },
    createElementNS(ns, tag) {
      return new ElementNode(tag, ns, document);
    },
    createTextNode(text) {
      return new TextNode(text);
    },
    getElementById(id) {
      return document.documentElement.querySelector(`#${id}`);
    },
    querySelector(sel) {
      return document.documentElement.querySelector(sel);
    },
    querySelectorAll(sel) {
      return document.documentElement.querySelectorAll(sel);
    },
    addEventListener(type, fn) {
      const key = String(type).toLowerCase();
      if (!docListeners.has(key)) docListeners.set(key, new Set());
      docListeners.get(key).add(fn);
    }
  };

  const html = document.createElement('html');
  const body = document.createElement('body');
  const app = document.createElement('main');
  app.setAttribute('id', 'app');
  html.appendChild(body);
  body.appendChild(app);
  document.documentElement = html;
  document.body = body;

  const activeTimers = new Set();
  const windowObj = {
    document,
    screen: { availHeight: 900 },
    innerHeight: 900,
    console,
    setTimeout(fn, ms, ...args) {
      const id = setTimeout(() => {
        activeTimers.delete(id);
        fn(...args);
      }, ms);
      if (typeof id.unref === 'function') id.unref();
      activeTimers.add(id);
      return id;
    },
    clearTimeout(id) {
      activeTimers.delete(id);
      clearTimeout(id);
    },
    addEventListener(type, fn) {
      const key = String(type).toLowerCase();
      if (!winListeners.has(key)) winListeners.set(key, new Set());
      winListeners.get(key).add(fn);
    },
    removeEventListener(type, fn) {
      const set = winListeners.get(String(type).toLowerCase());
      if (set) set.delete(fn);
    },
    dispatchEvent(ev) {
      const set = winListeners.get(String(ev.type).toLowerCase());
      if (set) {
        for (const fn of [...set]) fn(ev);
      }
    }
  };
  windowObj.window = windowObj;
  windowObj.globalThis = windowObj;
  windowObj.alert = () => {
    throw new Error('XSS trap triggered: alert() was called!');
  };
  windowObj.evil = () => {
    throw new Error('XSS trap triggered: evil() was called!');
  };

  return {
    window: windowObj,
    document,
    app,
    clearTimers() {
      for (const id of activeTimers) clearTimeout(id);
      activeTimers.clear();
    }
  };
}

// --- Test Utilities ---
async function flushMicrotasks(rounds = 8) {
  for (let i = 0; i < rounds; i += 1) {
    await Promise.resolve();
  }
}

function walkNodes(node, fn) {
  fn(node);
  if (node.childNodes) {
    for (const c of node.childNodes) walkNodes(c, fn);
  }
}

function extractInlineScript(htmlContent) {
  const matches = [...htmlContent.matchAll(/<script>([\s\S]*?)<\/script>/g)];
  assert.equal(matches.length, 1, 'ui/index.html should contain exactly one inline <script>');
  return matches[0][1];
}

function clone(v) {
  return JSON.parse(JSON.stringify(v));
}

function makeProject(overrides = {}) {
  return {
    key: 'proj_alpha',
    path: '/workspace/alpha',
    name: 'Alpha 项目',
    archived: false,
    updated_at: '04-19 10:00',
    last_agent: 'Claude Code',
    current_stage: '开发阶段',
    stages: {
      '开发阶段': {
        tasks: [
          { id: 't_1', title: '完成前端测试', direction: '测试', done: false },
          { id: 't_2', title: '搭建基础脚手架', direction: '架构', done: true }
        ]
      }
    },
    ...overrides
  };
}

async function runTests() {
  const htmlContent = fs.readFileSync(HTML_PATH, 'utf8');
  const scriptCode = extractInlineScript(htmlContent);
  const env = createDomEnvironment();

  const calls = {
    scanAgents: 0,
    applyAgents: [],
    setTaskDone: [],
    previewDelete: [],
    confirmDelete: [],
    savePrefs: [],
    setWindowHeight: []
  };

  let mockState = {
    onboarded: false,
    pinned: false,
    capabilities: null,
    prefs: { theme: 0, folded: false, collapsed: [], selected: '', restoreHintDismissed: false },
    projects: [makeProject()],
    scannedAgents: [
      { id: 'claude-code', name: 'Claude Code', detected: true, enabled: false, path: '~/.claude/skills/sync-todo' },
      { id: 'codex', name: 'Codex', detected: true, enabled: false, path: '~/.codex/skills/sync-todo' },
      { id: 'cursor', name: 'Cursor', detected: false, enabled: false, path: '~/.cursor/skills/sync-todo' }
    ],
    previewFailMode: null,
    confirmFailError: false
  };

  const resetCallLog = () => {
    calls.scanAgents = 0;
    calls.applyAgents = [];
    calls.setTaskDone = [];
    calls.previewDelete = [];
    calls.confirmDelete = [];
    calls.savePrefs = [];
    calls.setWindowHeight = [];
  };

  const VALID_TOKEN = 'abcd1234'.repeat(4);

  const mockBridge = {
    getSnapshot() {
      const snap = {
        projects: clone(mockState.projects),
        prefs: clone(mockState.prefs),
        onboarded: mockState.onboarded,
        pinned: mockState.pinned
      };
      if (mockState.capabilities) {
        snap.capabilities = clone(mockState.capabilities);
      }
      return snap;
    },
    scanAgents() {
      calls.scanAgents += 1;
      return clone(mockState.scannedAgents);
    },
    applyAgents(selectedIds) {
      calls.applyAgents.push(clone(selectedIds));
      const selected = new Set(selectedIds);
      mockState.onboarded = true;
      mockState.scannedAgents = mockState.scannedAgents.map((a) => ({
        ...a,
        enabled: selected.has(a.id)
      }));
      return {
        applied: selectedIds.length,
        agents: clone(mockState.scannedAgents)
      };
    },
    setTaskDone(id, done) {
      calls.setTaskDone.push({ id, done });
      for (const p of mockState.projects) {
        for (const s of Object.values(p.stages)) {
          for (const t of s.tasks) {
            if (t.id === id) t.done = done;
          }
        }
      }
      return mockBridge.getSnapshot();
    },
    previewDelete(key) {
      calls.previewDelete.push(key);
      const p = mockState.projects.find((item) => item.key === key);
      assert.ok(p, `Project ${key} not found in mock`);
      let remaining = 0;
      let total = 0;
      for (const s of Object.values(p.stages)) {
        for (const t of s.tasks) {
          total += 1;
          if (!t.done) remaining += 1;
        }
      }
      if (mockState.previewFailMode === 'mismatch') {
        return { key, name: p.name, token: VALID_TOKEN, remaining: remaining + 99, total: total + 99 };
      }
      return { key, name: p.name, token: VALID_TOKEN, remaining, total };
    },
    confirmDelete(key, token) {
      calls.confirmDelete.push({ key, token });
      if (mockState.confirmFailError) {
        throw new Error('snapshot changed on disk');
      }
      mockState.projects = mockState.projects.filter((p) => p.key !== key);
      return mockBridge.getSnapshot();
    },
    savePrefs(prefs) {
      calls.savePrefs.push(clone(prefs));
      mockState.prefs = { ...mockState.prefs, ...clone(prefs) };
      return null;
    },
    setPinned(pinned) {
      mockState.pinned = Boolean(pinned);
      return mockState.pinned;
    },
    setWindowHeight(height) {
      calls.setWindowHeight.push(height);
      return null;
    }
  };

  env.window.__TODO_MOCK_BRIDGE__ = mockBridge;
  const context = vm.createContext(env.window);
  vm.runInContext(scriptCode, context, { filename: 'ui/index.html#<script>' });
  await flushMicrotasks();

  const { app } = env;

  // =========================================================================
  // 1. 首次启动自动扫描 Agent 向导（onboarded: false）& 部分接入
  // =========================================================================
  assert.equal(calls.scanAgents, 1, 'onboarded:false should auto-trigger scanAgents()');
  const wizard = app.querySelector('section.note.wizard');
  assert.ok(wizard, 'Agent onboarding wizard should auto-open when onboarded is false');

  const claudeCb = wizard.querySelector('input[data-agent-id="claude-code"]');
  const codexCb = wizard.querySelector('input[data-agent-id="codex"]');
  assert.ok(claudeCb && claudeCb.checked, 'detected agent claude-code should be checked by default');
  assert.ok(codexCb && codexCb.checked, 'detected agent codex should be checked by default');
  assert.equal(wizard.querySelector('input[data-agent-id="cursor"]'), null, 'undetected agent should be collapsed initially');

  // 取消勾选 codex，实现部分接入（仅接入 claude-code）
  codexCb.click();
  await flushMicrotasks();
  const submitBtn = app.querySelector('.wizardFooter .control.primary');
  assert.ok(submitBtn, 'Submit button should exist in wizard footer');
  assert.equal(submitBtn.textContent, '接入所选 (1)', 'Button count should update to 1 after unchecking codex');

  submitBtn.click();
  await flushMicrotasks();

  assert.deepEqual(calls.applyAgents, [['claude-code']], 'applyAgents should receive only selected subset');
  assert.equal(app.querySelector('section.note.wizard'), null, 'Wizard should close after applying agents');
  const wideNotice = app.querySelector('.noticeWide');
  assert.ok(wideNotice && wideNotice.textContent.includes('已接入 1 个客户端'), 'Wide notice should appear after applying agents');

  // =========================================================================
  // 2. 再次打开 Agent 管理（点击 ⚙ 按钮 & 触发 open-agents-modal 事件）
  // =========================================================================
  const gearBtn = app.querySelector('button[aria-label="管理接入的 Agent"]');
  assert.ok(gearBtn, 'Topbar gear button should exist');
  assert.ok(gearBtn.querySelector('svg'), 'Topbar gear button should render crisp SVG icon');
  gearBtn.click();
  await flushMicrotasks();

  let reopenedWizard = app.querySelector('section.note.wizard');
  assert.ok(reopenedWizard, 'Clicking gear button should open agent management modal');
  assert.equal(reopenedWizard.querySelector('input[data-agent-id="claude-code"]').checked, true, 'enabled agent should be checked on reopen');
  assert.equal(reopenedWizard.querySelector('input[data-agent-id="codex"]').checked, false, 'disabled (even detected) agent should stay unchecked on reopen');

  const dismissBtn = reopenedWizard.querySelector('.wizardFooter .control');
  dismissBtn.click();
  await flushMicrotasks();
  assert.equal(app.querySelector('section.note.wizard'), null, 'Wizard should close on dismiss');

  // 通过 open-agents-modal 事件再次打开，并校验回显状态
  env.window.TodoBridge.emitLocal('open-agents-modal');
  await flushMicrotasks();
  reopenedWizard = app.querySelector('section.note.wizard');
  assert.ok(reopenedWizard, 'open-agents-modal event should open agent management modal');
  assert.equal(reopenedWizard.querySelector('input[data-agent-id="claude-code"]').checked, true);
  assert.equal(reopenedWizard.querySelector('input[data-agent-id="codex"]').checked, false);

  // 用 Escape 关闭管理窗口
  env.window.dispatchEvent({ type: 'keydown', key: 'Escape' });
  await flushMicrotasks();
  assert.equal(app.querySelector('section.note.wizard'), null, 'Escape should dismiss reopened modal');

  // =========================================================================
  // 3. XSS 免疫（项目名、任务标题、Agent 名注入恶意 HTML/JS）
  // =========================================================================
  const XSS_IMG = '<img src=x onerror=alert(1)>';
  const XSS_SCRIPT = '<script>evil()</script>';
  const xssProjectName = `项目 ${XSS_IMG} ${XSS_SCRIPT}`;
  const xssTaskTitle = `任务 ${XSS_SCRIPT} ${XSS_IMG}`;
  const xssAgentName = `Agent ${XSS_IMG} ${XSS_SCRIPT}`;

  mockState.onboarded = true;
  mockState.projects = [
    makeProject({
      key: 'proj_xss',
      path: '/workspace/xss',
      name: xssProjectName,
      last_agent: xssAgentName,
      stages: {
        [XSS_SCRIPT]: {
          tasks: [{ id: 't_xss', title: xssTaskTitle, direction: XSS_IMG, done: false }]
        }
      }
    })
  ];
  mockState.scannedAgents = [
    { id: 'xss-agent', name: xssAgentName, detected: true, enabled: true, path: XSS_SCRIPT }
  ];

  await env.window.TodoApp.reset();
  await flushMicrotasks();

  const assertNoScriptOrImgElements = (label) => {
    assert.equal(app.querySelectorAll('script, img').length, 0, `${label}: DOM must contain zero <script> or <img> elements`);
    walkNodes(app, (node) => {
      if (node.nodeType === 1) {
        assert.notEqual(node.localName, 'script', `${label}: found <script> element`);
        assert.notEqual(node.localName, 'img', `${label}: found <img> element`);
      }
    });
  };

  assertNoScriptOrImgElements('MainBoard');
  const textNodesMain = [];
  walkNodes(app, (n) => { if (n.nodeType === 3) textNodesMain.push(n.textContent); });
  const joinedText = textNodesMain.join('\n');
  assert.ok(joinedText.includes(xssProjectName), 'Malicious project name should render as plain text');
  assert.ok(joinedText.includes(xssTaskTitle), 'Malicious task title should render as plain text');
  assert.ok(app.outerHTML.includes('&lt;script&gt;evil()&lt;/script&gt;'), 'outerHTML should escape injected script tag');

  // 检查 Agent 弹窗中的 Agent 名 XSS 免疫
  app.querySelector('button[aria-label="管理接入的 Agent"]').click();
  await flushMicrotasks();
  assertNoScriptOrImgElements('AgentsWizard');
  const agentNameSpan = app.querySelector('.agentName');
  assert.equal(agentNameSpan.textContent, xssAgentName, 'Malicious agent name should render strictly as text');
  app.querySelector('.wizardFooter .control').click();
  await flushMicrotasks();

  // 检查删除确认弹窗中的项目名 XSS 免疫
  app.querySelector('button.trash').click();
  await flushMicrotasks();
  assertNoScriptOrImgElements('ConfirmDialog');
  assert.ok(app.querySelector('[role="alertdialog"]').textContent.includes(xssProjectName), 'Malicious project name in confirm dialog should render as text');
  app.querySelector('[role="alertdialog"] .cancel-btn').click();
  await flushMicrotasks();

  // =========================================================================
  // 4. 任务勾选与撤销 + @done 视图恢复 + 永久关闭恢复提示
  // =========================================================================
  mockState.projects = [makeProject()];
  mockState.prefs = { theme: 0, folded: false, collapsed: [], selected: '', restoreHintDismissed: false };
  resetCallLog();
  await env.window.TodoApp.reset();
  await flushMicrotasks();

  const taskCb = app.querySelector('input[type="checkbox"][data-task-id="t_1"]');
  assert.ok(taskCb, 'Unfinished task t_1 checkbox should exist');
  taskCb.click();
  await flushMicrotasks();

  assert.deepEqual(calls.setTaskDone, [{ id: 't_1', done: true }], 'Checking task should call setTaskDone(id, true)');
  assert.equal(app.querySelector('input[type="checkbox"][data-task-id="t_1"]'), null, 'Completed task should leave active view');

  const undoBtn = app.querySelector('.notice .recover');
  assert.ok(undoBtn && undoBtn.textContent === '撤销', 'Notice bar with 撤销 button should appear');
  undoBtn.click();
  await flushMicrotasks();

  assert.deepEqual(calls.setTaskDone, [
    { id: 't_1', done: true },
    { id: 't_1', done: false }
  ], 'Clicking 撤销 should call setTaskDone(id, false)');
  assert.ok(app.querySelector('input[type="checkbox"][data-task-id="t_1"]'), 'Undone task should reappear in active view');

  // 切换到 @done 视图（t_2 原本就是 done: true）
  const doneTab = app.querySelectorAll('nav.views button')[1];
  assert.ok(doneTab && doneTab.textContent.startsWith('已完成'), '@done view tab should exist');
  doneTab.click();
  await flushMicrotasks();

  assert.equal(env.window.TodoApp.getState().selected, '@done', 'State should switch to @done');
  const restoreHint = app.querySelector('.restoreHint');
  assert.ok(restoreHint, 'Restore hint should appear in @done view');

  const recoverBtn = app.querySelector('button.recover[aria-label="恢复 搭建基础脚手架"]');
  assert.ok(recoverBtn && recoverBtn.textContent === '恢复', 'Restore button should render in @done view');
  recoverBtn.click();
  await flushMicrotasks();

  assert.deepEqual(calls.setTaskDone.at(-1), { id: 't_2', done: false }, 'Clicking 恢复 should call setTaskDone(t_2, false)');
  assert.equal(app.querySelector('button.recover[aria-label="恢复 搭建基础脚手架"]'), null, 'Restored task should leave @done view');

  // 永久关闭恢复提示
  const dismissHintBtn = app.querySelector('.restoreHint button[aria-label="不再显示恢复提示"]');
  assert.ok(dismissHintBtn, 'Dismiss button on restore hint should exist');
  dismissHintBtn.click();
  await flushMicrotasks();

  assert.equal(app.querySelector('.restoreHint'), null, 'Restore hint should disappear after dismissal');
  assert.equal(calls.savePrefs.at(-1).restoreHintDismissed, true, 'savePrefs should persist restoreHintDismissed: true');

  // 切回全部未完成后再切回 @done，恢复提示保持隐藏
  app.querySelectorAll('nav.views button')[0].click();
  await flushMicrotasks();
  app.querySelectorAll('nav.views button')[1].click();
  await flushMicrotasks();
  assert.equal(app.querySelector('.restoreHint'), null, 'Restore hint should remain dismissed');

  // 回到全部未完成视图准备测试删除
  app.querySelectorAll('nav.views button')[0].click();
  await flushMicrotasks();

  // =========================================================================
  // 5. 整组删除二次确认（信息核对、快照不一致失败保留项目、再次确认成功移除）
  // =========================================================================
  mockState.projects = [makeProject()];
  resetCallLog();
  await env.window.TodoApp.reset();
  await flushMicrotasks();

  // 5a. previewDelete 阶段返回不一致信息 -> 报错并保留项目
  mockState.previewFailMode = 'mismatch';
  app.querySelector('button.trash').click();
  await flushMicrotasks();

  assert.deepEqual(calls.previewDelete, ['proj_alpha']);
  assert.equal(app.querySelector('[role="alertdialog"]'), null, 'Mismatch preview should not open confirm dialog');
  assert.ok(app.querySelector('aside[role="alert"]')?.textContent.includes('未能核对项目'), 'Warning should show on preview mismatch');
  assert.ok(app.querySelector('article[data-project-path="/workspace/alpha"]'), 'Project should remain on preview mismatch');

  // 5b. previewDelete 成功 -> 显示项目名、任务总数/未完成数；confirmDelete 时模拟快照不一致失败
  mockState.previewFailMode = null;
  mockState.confirmFailError = true;
  app.querySelector('button.trash').click();
  await flushMicrotasks();

  const dialog = app.querySelector('section.dialog[role="alertdialog"]');
  assert.ok(dialog, 'Confirm delete dialog should open');
  assert.equal(env.document.activeElement, dialog.querySelector('.cancel-btn'), 'Cancel button should receive focus when confirm dialog opens');
  assert.ok(dialog.textContent.includes('删除「Alpha 项目」的全部待办？'), 'Dialog should display project name');
  assert.ok(dialog.textContent.includes('共 2 项，其中 1 项未完成'), 'Dialog should display total and remaining task counts');

  dialog.querySelector('button.danger').click();
  await flushMicrotasks();

  assert.equal(calls.confirmDelete.length, 1);
  assert.deepEqual(calls.confirmDelete[0], { key: 'proj_alpha', token: VALID_TOKEN });
  assert.equal(app.querySelector('[role="alertdialog"]'), null, 'Dialog closes on confirm failure');
  assert.ok(app.querySelector('aside[role="alert"]')?.textContent.includes('项目可能已变化'), 'Warning should show on confirm snapshot mismatch');
  assert.ok(app.querySelector('article[data-project-path="/workspace/alpha"]'), 'Project must still exist after failed delete');

  // 5c. 再次核对并确认删除成功 -> 调用 confirmDelete 并移除项目
  mockState.confirmFailError = false;
  app.querySelector('button.trash').click();
  await flushMicrotasks();
  app.querySelector('section.dialog[role="alertdialog"] button.danger').click();
  await flushMicrotasks();

  assert.equal(calls.confirmDelete.length, 2);
  assert.equal(app.querySelector('article[data-project-path="/workspace/alpha"]'), null, 'Project should be removed after confirmed delete');
  assert.ok(app.querySelector('.notice')?.textContent.includes('已删除整组待办'), 'Delete success notice should be shown');

  // =========================================================================
  // 6. 5 套主题切换与折叠（folded: true -> setWindowHeight(52)）
  // =========================================================================
  mockState.projects = [makeProject()];
  mockState.prefs = { theme: 0, folded: false, collapsed: [], selected: '', restoreHintDismissed: true };
  resetCallLog();
  await env.window.TodoApp.reset();
  await flushMicrotasks();

  const swatches = app.querySelectorAll('.palette .swatch');
  assert.equal(swatches.length, 5, 'Should render exactly 5 .swatch theme buttons');

  for (let i = 0; i < 5; i += 1) {
    const btn = app.querySelectorAll('.palette .swatch')[i];
    btn.click();
    await flushMicrotasks();
    const updatedSwatches = app.querySelectorAll('.palette .swatch');
    assert.equal(updatedSwatches[i].getAttribute('aria-pressed'), 'true', `Swatch ${i} should become active`);
    assert.equal(calls.savePrefs.at(-1).theme, i, `savePrefs should persist theme ${i}`);
  }

  // 点击收起按钮（folded: true）
  calls.setWindowHeight = [];
  const foldBtn = app.querySelectorAll('.bar button.control').find((b) => b.getAttribute('aria-label') === '收起');
  assert.ok(foldBtn, 'Fold button 收起 should exist');
  assert.ok(foldBtn.querySelector('svg'), 'Fold button should render double-chevron SVG icon');
  foldBtn.click();
  await flushMicrotasks();

  assert.equal(env.window.TodoApp.getState().folded, true, 'State folded should become true');
  assert.ok(app.querySelector('section.note.folded'), '.note should have .folded class');
  assert.ok(calls.setWindowHeight.includes(52), 'Folding should call TodoBridge.setWindowHeight(52)');
  assert.equal(calls.savePrefs.at(-1).folded, true, 'savePrefs should persist folded: true');
  const unfoldBtn = app.querySelectorAll('.bar button.fold-btn')[0];
  assert.ok(unfoldBtn, 'Unfold button should exist when folded');
  assert.equal(unfoldBtn.getAttribute('aria-label'), '展开', 'Folded button aria-label should be 展开');
  assert.equal(unfoldBtn.getAttribute('aria-expanded'), 'false', 'Folded button aria-expanded should be false');
  assert.ok(unfoldBtn.querySelector('svg'), 'Unfold button should render double-chevron SVG icon');

  // =========================================================================
  // 7. 手动固定高度 (460) 打开/关闭 Agent 管理弹窗后恢复原高度
  // =========================================================================
  mockState.onboarded = true;
  mockState.projects = [makeProject()];
  mockState.prefs = { theme: 0, folded: false, collapsed: [], selected: '', restoreHintDismissed: true, height: 460 };
  resetCallLog();
  await env.window.TodoApp.reset();
  await flushMicrotasks();

  assert.equal(calls.setWindowHeight.at(-1), 460, 'Initial manual height should apply 460');

  calls.setWindowHeight = [];
  app.querySelector('button[aria-label="管理接入的 Agent"]').click();
  await flushMicrotasks();
  assert.ok(app.querySelector('section.note.wizard'), 'Agents modal should open');
  assert.ok(calls.setWindowHeight.length > 0 && calls.setWindowHeight.at(-1) !== 460, 'Opening modal should switch to modal auto height');

  calls.setWindowHeight = [];
  app.querySelector('.wizardFooter .control').click();
  await flushMicrotasks();
  assert.equal(app.querySelector('section.note.wizard'), null, 'Agents modal should close');
  assert.equal(calls.setWindowHeight.at(-1), 460, 'Closing modal should restore manual height 460');

  // =========================================================================
  // 8. Wayland capabilities 降级：always_on_top=false 时置顶按钮禁用且提示 Wayland
  // =========================================================================
  mockState.pinned = true;
  mockState.capabilities = { always_on_top: false, global_position: false };
  mockState.prefs = { theme: 0, folded: false, collapsed: [], selected: '', restoreHintDismissed: true };
  resetCallLog();
  await env.window.TodoApp.reset();
  await flushMicrotasks();

  const pinBtn = app.querySelectorAll('.bar button.control').at(-1);
  assert.ok(pinBtn, 'Pin button should exist in top bar');
  assert.equal(pinBtn.disabled, true, 'Pin button should be disabled when always_on_top is false');
  assert.equal(pinBtn.hasAttribute('disabled'), true, 'Pin button should have disabled attribute');
  assert.ok((pinBtn.getAttribute('title') || '').includes('Wayland'), 'Pin button title should mention Wayland');
  assert.equal(pinBtn.getAttribute('aria-label'), '置顶', 'Disabled Wayland pin button should have aria-label 置顶');
  assert.ok(pinBtn.querySelector('svg'), 'Pin button should render pushpin SVG icon');

  mockState.capabilities = null;
  mockState.pinned = false;
  await env.window.TodoApp.reset();
  await flushMicrotasks();
  const activePinBtn = app.querySelectorAll('.bar button.control').at(-1);
  assert.equal(activePinBtn.getAttribute('aria-label'), '置顶', 'Unpinned button aria-label should be 置顶');
  assert.equal(activePinBtn.getAttribute('aria-pressed'), 'false', 'Unpinned button aria-pressed should be false');
  activePinBtn.click();
  await flushMicrotasks();
  const pinnedBtn = app.querySelectorAll('.bar button.control').at(-1);
  assert.equal(pinnedBtn.getAttribute('aria-label'), '取消置顶', 'Pinned button aria-label should be 取消置顶');
  assert.equal(pinnedBtn.getAttribute('aria-pressed'), 'true', 'Pinned button aria-pressed should be true');
  assert.ok(pinnedBtn.querySelector('svg'), 'Pinned button should still render pushpin SVG icon');

  // =========================================================================
  // 9. English i18n mode (setLang('en') & switching back to 'zh')
  // =========================================================================
  mockState.projects = [
    makeProject({
      key: 'proj_en',
      path: '/workspace/payment-api',
      name: 'payment-api',
      last_agent: 'Claude Code',
      updated_at: '14:28',
      current_stage: 'Stage 2',
      stages: {
        'Stage 2': {
          tasks: [
            { id: 'e_1', title: 'Verify webhook signatures', direction: 'API', done: false },
            { id: 'e_2', title: 'Add refund idempotency lock', direction: 'Backend', done: true }
          ]
        }
      }
    })
  ];
  mockState.prefs = { theme: 1, folded: false, collapsed: [], selected: '', restoreHintDismissed: false };
  mockState.pinned = false;
  await env.window.TodoApp.reset();
  await flushMicrotasks();

  env.window.TodoApp.setLang('en');
  assert.equal(env.window.TodoApp.getLang(), 'en');
  assert.equal(app.querySelector('.head strong').textContent, 'Project Todos', 'EN header should be Project Todos');
  const enTabs = app.querySelectorAll('nav.views button');
  assert.equal(enTabs[0].textContent, 'Open', 'EN open tab should be Open');
  assert.ok(enTabs[1].textContent.startsWith('Done '), 'EN done tab should start with Done ');
  assert.equal(app.querySelector('.bar button.fold-btn').getAttribute('aria-label'), 'Collapse', 'EN fold button should be Collapse');
  assert.equal(app.querySelector('.bar button.pin-btn').getAttribute('aria-label'), 'Pin', 'EN pin button should be Pin');
  assert.ok(!/[\u4e00-\u9fff]/.test(app.textContent), 'EN board text should contain zero Chinese characters');

  env.window.TodoApp.setLang('zh');
  assert.equal(env.window.TodoApp.getLang(), 'zh');
  assert.equal(app.querySelector('.head strong').textContent, '项目待办', 'ZH header should return to 项目待办');

  // =========================================================================
  // 10. Optimistic toggle rollback on backend error
  // =========================================================================
  const origSetTaskDone = mockBridge.setTaskDone;
  mockBridge.setTaskDone = () => Promise.reject(new Error('disk full'));
  mockState.projects = [makeProject()];
  mockState.prefs = { theme: 0, folded: false, collapsed: [], selected: '', restoreHintDismissed: true };
  await env.window.TodoApp.reset();
  await flushMicrotasks();

  const rollbackCb = app.querySelector('input[type="checkbox"][data-task-id="t_1"]');
  assert.ok(rollbackCb, 'Task t_1 checkbox should exist before optimistic failure');
  rollbackCb.click();
  await flushMicrotasks();
  assert.ok(app.querySelector('input[type="checkbox"][data-task-id="t_1"]'), 'Failed optimistic toggle should revert task back into active view');
  assert.ok(app.querySelector('aside[role="alert"]')?.textContent.includes('更新失败'), 'Warning alert should appear on optimistic rollback');
  mockBridge.setTaskDone = origSetTaskDone;

  env.clearTimers();
  console.log(`ALL UI SMOKE TESTS PASSED (ui/index.html size: ${htmlContent.length} chars / ${Buffer.byteLength(htmlContent, 'utf8')} bytes)`);
}

runTests().catch((err) => {
  console.error(err);
  process.exitCode = 1;
});
