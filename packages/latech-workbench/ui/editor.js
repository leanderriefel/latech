// This colors visible source. The raw analyzer and execution tokenizer live in Rust.
const visibleToken = /(\\(?:[a-zA-Z@]+|[^\n])|%[^\n]*|\$\$?|[{}])/;
const directives = new Set(["\\documentclass", "\\usepackage", "\\begin", "\\end", "\\input", "\\include"]);
const decoder = new TextDecoder();
const encoder = new TextEncoder();

function colorClass(token) {
  if (token[0] === "\\") return directives.has(token) ? "directive" : "command";
  if (token[0] === "%") return "comment";
  if (token[0] === "$") return "math";
  return "group";
}

function displaySource(view, text, previous) {
  // Captured tokens occupy odd slots. Even slots hold the uncolored text between them.
  const parts = text.length > 100_000 ? [text] : text.split(visibleToken);
  let first = 0;
  let start = view.firstChild;
  while (first < parts.length && parts[first] === previous[first]) {
    if (parts[first]) start = start.nextSibling;
    first++;
  }
  let last = parts.length;
  let oldLast = previous.length;
  let after = null;
  while (last > first && oldLast > first && parts[last - 1] === previous[oldLast - 1]) {
    last--;
    oldLast--;
    if (parts[last]) after = after ? after.previousSibling : view.lastChild;
  }
  while (start !== after) {
    const next = start.nextSibling;
    start.remove();
    start = next;
  }
  const fragment = document.createDocumentFragment();
  for (let index = first; index < last; index++) {
    if (!parts[index]) continue;
    if (index % 2 === 0) {
      fragment.append(parts[index]);
    } else {
      const token = document.createElement("span");
      token.className = "tok-" + colorClass(parts[index]);
      token.textContent = parts[index];
      fragment.append(token);
    }
  }
  view.insertBefore(fragment, after);
  return parts;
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
  const panel = document.getElementById("editor");
  const source = document.getElementById("source");
  const label = document.getElementById("source-label");
  const highlight = document.getElementById("highlight");
  const gutter = document.getElementById("line-numbers");
  const caret = document.getElementById("caret-position");
  const positions = new Map();
  let path;
  let starts = [0];
  let animation = 0;
  let needsHighlight = true;
  let highlighted = [];
  let gutterRange = "";

  function indexSource() {
    starts = [0];
    const text = source.value;
    for (let index = text.indexOf("\n"); index !== -1; index = text.indexOf("\n", index + 1)) {
      starts.push(index + 1);
    }
    needsHighlight = true;
  }

  function sync() {
    if (animation) return;
    animation = requestAnimationFrame(() => {
      animation = 0;
      if (needsHighlight) {
        highlighted = displaySource(highlight, source.value, highlighted);
        needsHighlight = false;
      }
      const {lineHeight, paddingTop} = getComputedStyle(source);
      const height = parseFloat(lineHeight);
      const offset = source.selectionDirection === "backward" ? source.selectionStart : source.selectionEnd;
      const line = findLine(starts, offset);
      const first = Math.max(0, Math.floor(source.scrollTop / height) - 2);
      const last = Math.min(starts.length, first + Math.ceil(source.clientHeight / height) + 6);
      const range = first + ":" + last;
      if (range !== gutterRange) {
        gutter.textContent = Array.from({length: last - first}, (_, index) => first + index + 1).join("\n");
        gutterRange = range;
      }
      highlight.style.transform = "translate(" + -source.scrollLeft + "px," + -source.scrollTop + "px)";
      gutter.style.transform = "translateY(" + (first * height - source.scrollTop) + "px)";
      panel.style.setProperty("--active-y", (parseFloat(paddingTop) + line * height - source.scrollTop) + "px");
      caret.textContent = "Ln " + (line + 1) + ", Col " + (offset - starts[line] + 1);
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
    onChange(source.value);
    sync();
  });
  for (const event of ["scroll", "select", "click", "keyup", "focus"]) source.addEventListener(event, sync);
  document.addEventListener("selectionchange", () => {
    if (document.activeElement === source) sync();
  });
  new ResizeObserver(sync).observe(source);
  return {open, reset, select, sync, focus: () => source.focus()};
}
