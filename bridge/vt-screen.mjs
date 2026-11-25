const PALETTE = ['#2a2f3a', '#e5555c', '#4fc26b', '#d6b25e', '#5c8ef2', '#b77ee0', '#3cbccf', '#c8ced9',
  '#5d6577', '#ff7b81', '#7ee08f', '#f2d27a', '#86abff', '#d3a0ff', '#6fdcea', '#ffffff'];
const hex = n => n.toString(16).padStart(2, '0');
function color256(n) {
  if (n < 16) return PALETTE[n];
  if (n < 232) { const v = n - 16; const c = x => (x === 0 ? 0 : 55 + x * 40); return `#${hex(c(Math.floor(v / 36)))}${hex(c(Math.floor(v / 6) % 6))}${hex(c(v % 6))}`; }
  const g = 8 + (n - 232) * 10; return `#${hex(g)}${hex(g)}${hex(g)}`;
}
// Symbols the panel's monospace font does not have are drawn by a fallback font with another width, which breaks
// column alignment of TUIs (menus, boxes, progress bars). They are replaced by look-alikes the font has.
const GLYPHS = new Map(Object.entries({
  '❯': '>', '›': '>', '⏵': '>', '▶': '>', '►': '>', '▸': '>', '➜': '>', '→': '>', '←': '<', '‹': '<', '◀': '<', '↑': '^', '↓': 'v',
  '✻': '*', '✶': '*', '✳': '*', '✢': '*', '✽': '*', '✦': '*', '★': '*', '☆': '*', '⏺': '*', '●': '*', '○': 'o', '◯': 'o', '◉': '@', '◎': '@',
  '•': '*', '∙': '.', '⋅': '.', '✓': 'v', '✔': 'v', '✗': 'x', '✘': 'x', '✕': 'x', '✖': 'x', '⚠': '!', '…': '.',
  '─': '-', '━': '-', '═': '=', '│': '|', '┃': '|', '║': '|', '╌': '-', '┄': '-', '╎': '|', '┆': '|',
  '╭': '+', '╮': '+', '╯': '+', '╰': '+', '┌': '+', '┐': '+', '└': '+', '┘': '+', '├': '+', '┤': '+', '┬': '+', '┴': '+', '┼': '+',
  '╔': '+', '╗': '+', '╚': '+', '╝': '+', '╠': '+', '╣': '+', '╦': '+', '╩': '+', '╬': '+', '⎿': '+', '⎡': '[', '⎣': '[', '⎤': ']', '⎦': ']',
  '█': '#', '▉': '#', '▊': '#', '▋': '#', '▌': '#', '▍': '|', '▎': '|', '▏': '|', '▐': '#', '░': '.', '▒': ':', '▓': '%', '▀': '"', '▄': '_',
  '■': '#', '□': '_', '▪': '*', '▫': '.', '◆': '*', '◇': 'o', '▲': '^', '△': '^', '▼': 'v', '▽': 'v',
}));
const BLANK = ' ';
export function charWidth(ch) {
  const code = ch.codePointAt(0);
  if (code >= 0x1100 && (code <= 0x115f || code >= 0x2e80 && code <= 0xa4cf || code >= 0xac00 && code <= 0xd7af || code >= 0xf900 && code <= 0xfaff
    || code >= 0xfe30 && code <= 0xfe4f || code >= 0xff01 && code <= 0xff60 || code >= 0xffe0 && code <= 0xffe6 || code >= 0x20000 && code <= 0x3fffd)) return 2;
  return /\p{Emoji_Presentation}/u.test(ch) ? 2 : 1;
}

export class VTScreen {
  constructor(columns = 100, rows = 30, respond = () => {}) {
    this.respond = respond; this.columns = columns; this.rows = rows;
    this.styles = [{}]; this.styleIds = new Map([['{}', 0]]); this.pen = {}; this.attr = 0;
    this.x = 0; this.y = 0; this.saved = [0, 0, 0]; this.history = []; this.lines = this.blank();
    this.state = 'text'; this.sequence = ''; this.top = 0; this.bottom = rows - 1;
    this.bracketedPaste = false; this.alternate = null; this.revision = 0; this.wrapPending = false;
    this.win32Input = false; this.cursorVisible = true;
    // historyBase = absolute number of history[0]; epoch changes when scrollback is wiped.
    this.historyBase = 0; this.epoch = 0;
  }
  // Styles are interned: a cell stores a small number, the panel receives the style objects it needs.
  styleId(pen) {
    const key = JSON.stringify(pen);
    let found = this.styleIds.get(key);
    if (found === undefined) { found = this.styles.length; this.styles.push({ ...pen }); this.styleIds.set(key, found); }
    return found;
  }
  // Erased cells keep only the current background color (like xterm).
  eraseAttr() { return this.pen.b ? this.styleId({ b: this.pen.b }) : 0; }
  row(attr = 0) { return { c: Array(this.columns).fill(BLANK), a: Array(this.columns).fill(attr) }; }
  blank() { return Array.from({ length: this.rows }, () => this.row()); }
  fill(row, attr, start = 0, end = this.columns) { row.c.fill(BLANK, start, end); row.a.fill(attr, start, end); }
  resize(columns, rows) {
    const old = this.lines;
    this.columns = columns; this.rows = rows; this.top = 0; this.bottom = rows - 1;
    this.lines = Array.from({ length: rows }, (_, i) => {
      const line = this.row();
      if (old[i]) for (let j = 0; j < Math.min(columns, old[i].c.length); j++) { line.c[j] = old[i].c[j]; line.a[j] = old[i].a[j]; }
      return line;
    });
    this.x = Math.min(this.x, columns - 1); this.y = Math.min(this.y, rows - 1); this.revision++;
  }
  // A line as the panel gets it: trailing blanks dropped unless they are colored (e.g. a highlighted menu row).
  encode(line) {
    let end = 0;
    for (let i = 0; i < line.c.length; i++) if (line.c[i] !== BLANK || (line.a[i] && (this.styles[line.a[i]].b || this.styles[line.a[i]].x & 16))) end = i + 1;
    let styled = false;
    for (let i = 0; i < end; i++) if (line.a[i]) { styled = true; break; }
    if (!styled) return line.c.slice(0, end).join('');
    const segments = [];
    for (let i = 0; i < end; i++) {
      const last = segments.at(-1);
      if (last && last[1] === line.a[i]) last[0] += line.c[i]; else segments.push([line.c[i], line.a[i]]);
    }
    return segments;
  }
  pushHistory(line) {
    this.history.push(this.encode(line));
    if (this.history.length > 1000) { this.history.shift(); this.historyBase++; }
  }
  scrollUp() {
    const removed = this.lines.splice(this.top, 1)[0];
    if (this.top === 0 && !this.alternate) this.pushHistory(removed);
    this.lines.splice(this.bottom, 0, this.row(this.eraseAttr()));
  }
  scrollDown() { this.lines.splice(this.top, 0, this.row(this.eraseAttr())); this.lines.splice(this.bottom + 1, 1); }
  lineFeed() {
    this.wrapPending = false;
    if (this.y === this.bottom) this.scrollUp();
    else this.y = Math.min(this.rows - 1, this.y + 1);
  }
  write(source) {
    for (let ch of source) {
      if (this.state === 'osc') { if (ch === '\x07') this.state = 'text'; else if (ch === '\x1b') this.state = 'osc-escape'; continue; }
      if (this.state === 'osc-escape') { this.state = ch === '\\' ? 'text' : 'osc'; continue; }
      if (this.state === 'charset') { this.state = 'text'; continue; }
      if (this.state === 'escape') {
        this.state = 'text';
        if (ch === '[') { this.state = 'csi'; this.sequence = ''; }
        else if (ch === ']' || ch === 'P' || ch === '_' || ch === '^') this.state = 'osc';
        else if ('()*+'.includes(ch)) this.state = 'charset';
        else if (ch === '7') this.saved = [this.x, this.y, this.attr, this.pen];
        else if (ch === '8') this.restoreCursor();
        else if (ch === 'D') this.lineFeed();
        else if (ch === 'E') { this.x = 0; this.lineFeed(); }
        else if (ch === 'M') { if (this.y > this.top) this.y--; else this.scrollDown(); }
        else if (ch === 'c') { this.lines = this.blank(); this.x = this.y = 0; this.pen = {}; this.attr = 0; this.cursorVisible = true; }
        continue;
      }
      if (this.state === 'csi') {
        if (ch >= '@' && ch <= '~') { this.csi(ch, this.sequence); this.state = 'text'; }
        else if (this.sequence.length < 128) this.sequence += ch;
        else this.state = 'text';
        continue;
      }
      if (ch === '\x1b') { this.state = 'escape'; continue; }
      if (ch === '\r') { this.x = 0; this.wrapPending = false; continue; }
      if (ch === '\n' || ch === '\x0b' || ch === '\x0c') { this.lineFeed(); continue; }
      if (ch === '\b') { this.x = Math.max(0, this.x - 1); this.wrapPending = false; continue; }
      if (ch === '\t') { this.x = Math.min(this.columns - 1, (Math.floor(this.x / 8) + 1) * 8); continue; }
      if (ch < ' ' || ch === '\x7f') continue;
      this.put(GLYPHS.get(ch) ?? ch);
    }
    this.revision++;
  }
  put(ch) {
    // Combining characters stay with the previous cell. Wide CJK/emoji reserve a second cell (same widths as conhost,
    // otherwise ConPTY's incremental repaints land one cell or one row off and leave stale text behind).
    if (/\p{Mark}/u.test(ch) || ch === '\u200d' || ch === '\ufe0f') { if (this.x > 0) this.lines[this.y].c[this.x - 1] += ch; return; }
    this.lastChar = ch;
    if (this.wrapPending) { this.x = 0; this.lineFeed(); }
    const width = charWidth(ch);
    if (width === 2 && this.x + 1 >= this.columns) { this.x = 0; this.lineFeed(); }
    const line = this.lines[this.y];
    line.c[this.x] = ch; line.a[this.x] = this.attr;
    if (width === 2) { line.c[this.x + 1] = ''; line.a[this.x + 1] = this.attr; }
    this.x += width;
    if (this.x >= this.columns) { this.x = this.columns - 1; this.wrapPending = true; }
  }
  restoreCursor() {
    const [x, y, attr, pen] = this.saved;
    this.x = Math.min(x, this.columns - 1); this.y = Math.min(y, this.rows - 1);
    if (pen) { this.pen = pen; this.attr = attr; }
    this.wrapPending = false;
  }
  sgr(values) {
    const pen = { ...this.pen };
    if (!values.length) values = [0];
    for (let i = 0; i < values.length; i++) {
      const v = values[i];
      if (v === 0) { for (const key of Object.keys(pen)) delete pen[key]; }
      else if (v === 1) pen.x = (pen.x | 1);
      else if (v === 2) pen.x = (pen.x | 2);
      else if (v === 3) pen.x = (pen.x | 4);
      else if (v === 4 || v === 21) pen.x = (pen.x | 8);
      else if (v === 7) pen.x = (pen.x | 16);
      else if (v === 9) pen.x = (pen.x | 32);
      else if (v === 22) pen.x = (pen.x & ~3);
      else if (v === 23) pen.x = (pen.x & ~4);
      else if (v === 24) pen.x = (pen.x & ~8);
      else if (v === 27) pen.x = (pen.x & ~16);
      else if (v === 29) pen.x = (pen.x & ~32);
      else if (v >= 30 && v <= 37) pen.f = PALETTE[v - 30];
      else if (v >= 90 && v <= 97) pen.f = PALETTE[v - 90 + 8];
      else if (v === 39) delete pen.f;
      else if (v >= 40 && v <= 47) pen.b = PALETTE[v - 40];
      else if (v >= 100 && v <= 107) pen.b = PALETTE[v - 100 + 8];
      else if (v === 49) delete pen.b;
      else if (v === 38 || v === 48) {
        const key = v === 38 ? 'f' : 'b';
        if (values[i + 1] === 5 && values[i + 2] !== undefined) { pen[key] = color256(values[i + 2] & 255); i += 2; }
        else if (values[i + 1] === 2 && values[i + 4] !== undefined) {
          pen[key] = `#${hex(values[i + 2] & 255)}${hex(values[i + 3] & 255)}${hex(values[i + 4] & 255)}`; i += 4;
        }
      }
    }
    if (!pen.x) delete pen.x;
    this.pen = pen; this.attr = this.styleId(pen);
  }
  csi(final, sequence) {
    const mode = sequence.startsWith('?');
    if (/[ !"$']$/.test(sequence)) return; // DECSCUSR, soft reset and similar: nothing to draw
    const values = sequence.replace(/^[?>=]/, '').split(/[;:]/).map(s => Number(s) || 0);
    if (final === 'm' && !mode && !sequence.startsWith('>')) { this.sgr(sequence === '' ? [] : values); return; }
    const n = values[0] || 1; const clampX = x => Math.max(0, Math.min(this.columns - 1, x));
    const clampY = y => Math.max(0, Math.min(this.rows - 1, y));
    if (!['h', 'l', 'n', 'c'].includes(final)) this.wrapPending = false;
    const line = this.lines[this.y]; const erase = this.eraseAttr();
    if (final === 'A') this.y = clampY(this.y - n);
    else if (final === 'B' || final === 'e') this.y = clampY(this.y + n);
    else if (final === 'C' || final === 'a') this.x = clampX(this.x + n);
    else if (final === 'D') this.x = clampX(this.x - n);
    else if (final === 'E') { this.x = 0; this.y = clampY(this.y + n); }
    else if (final === 'F') { this.x = 0; this.y = clampY(this.y - n); }
    else if (final === 'G' || final === '`') this.x = clampX(n - 1);
    else if (final === 'd') this.y = clampY(n - 1);
    else if (final === 'H' || final === 'f') { this.y = clampY(n - 1); this.x = clampX((values[1] || 1) - 1); }
    else if (final === 'K') {
      const start = values[0] === 1 || values[0] === 2 ? 0 : this.x;
      const end = values[0] === 1 ? this.x + 1 : this.columns;
      this.fill(line, erase, start, end);
    } else if (final === 'J') {
      if (values[0] === 2 || values[0] === 3) {
        for (const row of this.lines) this.fill(row, erase);
        if (values[0] === 3) { this.history = []; this.historyBase = 0; this.epoch++; }
      } else if (values[0] === 1) { for (let y = 0; y < this.y; y++) this.fill(this.lines[y], erase); this.fill(line, erase, 0, this.x + 1); }
      else { this.fill(line, erase, this.x); for (let y = this.y + 1; y < this.rows; y++) this.fill(this.lines[y], erase); }
    } else if (final === 's' && !mode) this.saved = [this.x, this.y, this.attr, this.pen];
    else if (final === 'u' && !mode) this.restoreCursor();
    else if (final === 'r' && !mode) { this.top = clampY(n - 1); this.bottom = Math.max(this.top, clampY((values[1] || this.rows) - 1)); this.x = this.y = 0; }
    else if (final === 'P') {
      const count = Math.min(n, this.columns - this.x);
      line.c.splice(this.x, count); line.a.splice(this.x, count);
      while (line.c.length < this.columns) { line.c.push(BLANK); line.a.push(erase); }
    } else if (final === '@') {
      const count = Math.min(n, this.columns - this.x);
      line.c.splice(this.x, 0, ...Array(count).fill(BLANK)); line.a.splice(this.x, 0, ...Array(count).fill(erase));
      line.c.length = this.columns; line.a.length = this.columns;
    } else if (final === 'b' && !mode) {
      // REP: ConPTY draws runs of one character (box borders, rules, padding) as the character plus a repeat count.
      if (this.lastChar) for (let i = 0; i < Math.min(n, this.columns * this.rows); i++) this.put(this.lastChar);
    } else if (final === 'X') this.fill(line, erase, this.x, Math.min(this.columns, this.x + n));
    else if (final === 'L' || final === 'M') {
      if (this.y < this.top || this.y > this.bottom) return;
      for (let i = 0; i < Math.min(n, this.rows); i++) {
        if (final === 'L') { this.lines.splice(this.y, 0, this.row(erase)); this.lines.splice(this.bottom + 1, 1); }
        else { this.lines.splice(this.y, 1); this.lines.splice(this.bottom, 0, this.row(erase)); }
      }
    } else if (final === 'S' && !mode) {
      // Scroll up (used by inline TUIs such as Codex to push finished messages above their viewport):
      // lines leaving the top of the screen go to scrollback like a normal line feed.
      for (let i = 0; i < Math.min(n, this.rows); i++) this.scrollUp();
    }
    else if (final === 'T' && !mode) { for (let i = 0; i < Math.min(n, this.rows); i++) this.scrollDown(); }
    else if (mode && (final === 'h' || final === 'l')) {
      for (const value of values) {
        if (value === 25) this.cursorVisible = final === 'h';
        if (value === 9001) this.win32Input = final === 'h';
        if (value === 2004) this.bracketedPaste = final === 'h';
        if ([47, 1047, 1049].includes(value)) {
          if (final === 'h' && !this.alternate) { this.alternate = { lines: this.lines, x: this.x, y: this.y }; this.lines = this.blank(); this.x = this.y = 0; }
          else if (final === 'l' && this.alternate) { this.lines = this.alternate.lines; this.x = this.alternate.x; this.y = this.alternate.y; this.alternate = null; }
        }
      }
    } else if (final === 'n' && values[0] === 6) this.respond(`\x1b[${this.y + 1};${this.x + 1}R`);
    else if (final === 'n' && values[0] === 5) this.respond('\x1b[0n');
    else if (final === 'c' && !sequence.startsWith('>')) this.respond('\x1b[?1;2c');
  }
  // Style objects used by these lines (panel caches them by id).
  stylesFor(lines) {
    const used = {};
    for (const line of lines) if (Array.isArray(line)) for (const [, id] of line) if (id && !used[id]) used[id] = this.styles[id];
    return used;
  }
  visibleLines() {
    const visible = this.lines.map(line => this.encode(line));
    while (visible.length > this.y + 1 && (visible.at(-1) === '' || (Array.isArray(visible.at(-1)) && !visible.at(-1).length))) visible.pop();
    return visible;
  }
  // Incremental view for the Studio panel: only history lines the client does not have yet, plus the screen.
  delta(have, epoch) {
    const visible = this.visibleLines();
    const total = this.historyBase + this.history.length;
    const known = Number(epoch) === this.epoch ? Math.max(Number(have) || 0, this.historyBase) : this.historyBase;
    const from = Math.max(known, total - 1000);
    const history = this.history.slice(from - this.historyBase);
    return { format: 'lines', revision: this.revision, columns: this.columns, rows: this.rows, epoch: this.epoch,
      base: this.historyBase, total, from, history, screen: visible, styles: this.stylesFor([...history, ...visible]),
      alternate: !!this.alternate, cursor: { x: this.x, y: this.y, visible: this.cursorVisible }, bracketedPaste: this.bracketedPaste };
  }
  snapshot() {
    const plain = line => Array.isArray(line) ? line.map(s => s[0]).join('') : line;
    const visible = this.visibleLines().map(plain);
    return { text: [...(this.alternate ? [] : this.history.map(plain)), ...visible].join('\n'), revision: this.revision, columns: this.columns, rows: this.rows, cursor: { x: this.x, y: this.y, line: (this.alternate ? 0 : this.history.length) + this.y }, bracketedPaste: this.bracketedPaste };
  }
}
