// This colors visible source. The raw analyzer and execution tokenizer live in Rust.
const visibleToken = /(\\(?:[a-zA-Z@]+|[^\n])|%[^\n]*|\$\$?|[{}])/;
const coloredLimit = 100_000;
const directives = new Set(["\\documentclass", "\\usepackage", "\\begin", "\\end", "\\input", "\\include"]);
const decoder = new TextDecoder();
const encoder = new TextEncoder();

function colorClass(token) {
  if (token[0] === "\\") return directives.has(token) ? "directive" : "command";
  if (token[0] === "%") return "comment";
  if (token[0] === "$") return "math";
  return "group";
}

function sourceRow(text, colored) {
  const element = document.createElement("span");
  element.className = "source-row";
  // Captured tokens occupy odd slots. Even slots hold the uncolored text between them.
  const parts = colored ? text.split(visibleToken) : [text];
  for (let index = 0; index < parts.length; index++) {
    if (!parts[index]) continue;
    if (index % 2 === 0) {
      element.append(parts[index]);
    } else {
      const token = document.createElement("span");
      token.className = "tok-" + colorClass(parts[index]);
      token.textContent = parts[index];
      element.append(token);
    }
  }
  return {text, colored, element};
}

// Only the lines near the viewport exist in the page. No token crosses a line break, so
// each row colors on its own and rows whose text is still visible keep their layout.
function showRows(view, rows, lines, colored) {
  const next = [];
  let kept = 0;
  for (const text of lines) {
    let match = kept;
    while (match < rows.length && (rows[match].text !== text || rows[match].colored !== colored)) match++;
    if (match < rows.length) {
      while (kept < match) rows[kept++].element.remove();
      next.push(rows[kept++]);
    } else {
      const row = sourceRow(text, colored);
      view.insertBefore(row.element, rows[kept]?.element ?? null);
      next.push(row);
    }
  }
  while (kept < rows.length) rows[kept++].element.remove();
  return next;
}

function findLine(starts, offset) {
  let low = 0;
  let high = starts.length;
  while (low + 1 < high) {
    const mid = Math.floor((low + high) / 2);
    if (starts[mid] <= offset) low = mid;
    else high = mid;
  }
  return low;
}

export function attachEditor(onChange) {
  const activeLine = document.querySelector("#editor .editor-line");
  const source = document.getElementById("source");
  const label = document.getElementById("source-label");
  const highlight = document.getElementById("highlight");
  const gutter = document.getElementById("line-numbers");
  const caret = document.getElementById("caret-position");
  const positions = new Map();
  let path;
  let starts = [0];
  let animation = 0;
  let text = "";
  let rows = [];
  let shownText;
  let shownRange = "";

  function indexSource() {
    starts = [0];
    text = source.value;
    for (let index = text.indexOf("\n"); index !== -1; index = text.indexOf("\n", index + 1)) {
      starts.push(index + 1);
    }
  }

  function render() {
    const {lineHeight, paddingTop} = getComputedStyle(source);
    const height = parseFloat(lineHeight);
    const offset = source.selectionDirection === "backward" ? source.selectionStart : source.selectionEnd;
    const line = findLine(starts, offset);
    const first = Math.max(0, Math.floor(source.scrollTop / height) - 2);
    const last = Math.min(starts.length, first + Math.ceil(source.clientHeight / height) + 6);
    const range = first + ":" + last;
    if (range !== shownRange || text !== shownText) {
      const end = last < starts.length ? starts[last] - 1 : text.length;
      rows = showRows(highlight, rows, text.slice(starts[first], end).split("\n"), text.length <= coloredLimit);
      shownText = text;
    }
    if (range !== shownRange) {
      gutter.textContent = Array.from({length: last - first}, (_, index) => first + index + 1).join("\n");
      shownRange = range;
    }
    const top = first * height - source.scrollTop;
    highlight.style.transform = "translate(" + -source.scrollLeft + "px," + top + "px)";
    gutter.style.transform = "translateY(" + top + "px)";
    activeLine.style.setProperty("--active-y", (parseFloat(paddingTop) + line * height - source.scrollTop) + "px");
    caret.textContent = "Ln " + (line + 1) + ", Col " + (offset - starts[line] + 1);
  }

  function sync() {
    if (animation) return;
    animation = requestAnimationFrame(() => {
      animation = 0;
      render();
    });
  }

  function open(next, value) {
    if (path === next) return;
    if (path !== undefined) {
      positions.set(path, {
        start: source.selectionStart,
        end: source.selectionEnd,
        top: source.scrollTop,
        left: source.scrollLeft,
      });
    }
    path = next;
    label.textContent = "LaTeX source for " + path;
    source.value = value;
    indexSource();
    const position = positions.get(path);
    source.setSelectionRange(position?.start ?? 0, position?.end ?? 0);
    source.scrollTop = position?.top ?? 0;
    source.scrollLeft = position?.left ?? 0;
    sync();
  }

  function point(position) {
    const line = Math.max(0, Math.min(starts.length - 1, position.line));
    const next = starts[line + 1];
    return Math.max(starts[line], Math.min(next === undefined ? source.value.length : next - 1,
      starts[line] + position.character));
  }

  function select(location, original) {
    source.focus();
    if (location.range) {
      source.setSelectionRange(point(location.range.start), point(location.range.end));
    } else if (location.localSpan) {
      const bytes = encoder.encode(original);
      const start = decoder.decode(bytes.subarray(0, location.localSpan.start)).replace(/\r\n?/g, "\n").length;
      const end = decoder.decode(bytes.subarray(0, location.localSpan.end)).replace(/\r\n?/g, "\n").length;
      source.setSelectionRange(start, end);
    } else {
      return;
    }
    const line = findLine(starts, source.selectionStart);
    const height = parseFloat(getComputedStyle(source).lineHeight);
    source.scrollTop = Math.max(0, line * height - source.clientHeight / 3);
    const canvas = document.createElement("canvas");
    const context = canvas.getContext("2d");
    if (context) {
      const style = getComputedStyle(source);
      context.font = style.fontSize + " " + style.fontFamily;
      const column = source.value.slice(starts[line], source.selectionStart).replaceAll("\t", "  ");
      source.scrollLeft = Math.max(0, context.measureText(column).width - source.clientWidth / 2);
    }
    sync();
  }

  function reset() {
    path = undefined;
    positions.clear();
  }

  source.addEventListener("input", () => {
    indexSource();
    onChange(text);
    sync();
  });
  for (const event of ["scroll", "select", "click", "keyup", "focus"]) source.addEventListener(event, sync);
  document.addEventListener("selectionchange", () => {
    if (document.activeElement === source) sync();
  });
  // Resize callbacks run before paint, so newly exposed lines are highlighted in the same frame.
  new ResizeObserver(render).observe(source);
  return {open, reset, select, sync, focus: () => source.focus()};
}
