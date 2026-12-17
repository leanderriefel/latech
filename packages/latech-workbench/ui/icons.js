const paths = {
  brand: '<path d="M5 4v15h13M10 4v10h8"/><path d="M16 5h4m-2-2v4"/>',
  plus: '<path d="M12 5v14M5 12h14"/>',
  more: '<circle cx="5" cy="12" r="1"/><circle cx="12" cy="12" r="1"/><circle cx="19" cy="12" r="1"/>',
  paper: '<path d="M14 3H6a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V9z"/><path d="M14 3v6h6M8 13h8m-8 4h6"/>',
  code: '<path d="m8 6-6 6 6 6m8-12 6 6-6 6m-2-15-4 18"/>',
  macro: '<path d="M5 5h14M5 19h14M11 8l-1 8m5-8-1 8m-6-5h10m-11 3h10"/>',
  folder: '<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>',
  chevron: '<path d="m6 9 6 6 6-6"/>',
  next: '<path d="m9 6 6 6-6 6"/>',
  arrow: '<path d="M5 12h14m-6-6 6 6-6 6"/>',
  arrowUpRight: '<path d="M7 17 17 7M7 7h10v10"/>',
  play: '<path d="M8 5.5v13a.75.75 0 0 0 1.15.63l10-6.5a.75.75 0 0 0 0-1.26l-10-6.5A.75.75 0 0 0 8 5.5Z" fill="currentColor" stroke="none"/>',
  download: '<path d="M12 3v12m-5-5 5 5 5-5M4 16v3a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-3"/>',
  upload: '<path d="M12 16V4m-5 5 5-5 5 5M4 16v3a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-3"/>',
  edit: '<path d="m10 17-5 2 2-5L17 4l3 3L10 17Zm4-10 3 3"/>',
  trash: '<path d="M3 6h18M8 6V3h8v3M5 6l1 14h12l1-14m-9 4v6m4-6v6"/>',
  close: '<path d="m6 6 12 12M18 6 6 18"/>',
  check: '<path d="m5 12 4 4L19 6"/>',
  alert: '<circle cx="12" cy="12" r="9"/><path d="M12 8v4m0 4h.01"/>',
  warning: '<path d="m11 4-8 14a1 1 0 0 0 .9 1.5h16.2A1 1 0 0 0 21 18L13 4a1.2 1.2 0 0 0-2 0Zm1 5v4m0 3h.01"/>',
  terminal: '<rect x="3" y="5" width="18" height="14" rx="2"/><path d="m7 9 3 3-3 3m6 0h4"/>',
  book: '<path d="M12 6v14m0-14c-2-2-5-2-9-2v14c4 0 7 0 9 2m0-14c2-2 5-2 9-2v14c-4 0-7 0-9 2"/>',
};

const templates = new Map();

export function icon(name) {
  const template = templates.get(name);
  if (template) return template.cloneNode(true);
  const graphic = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  graphic.setAttribute("viewBox", "0 0 24 24");
  graphic.setAttribute("aria-hidden", "true");
  graphic.setAttribute("focusable", "false");
  graphic.classList.add("icon");
  graphic.innerHTML = paths[name];
  if (Object.hasOwn(paths, name)) templates.set(name, graphic.cloneNode(true));
  return graphic;
}

export function installIcons() {
  for (const placeholder of document.querySelectorAll("[data-icon]")) {
    placeholder.replaceWith(icon(placeholder.dataset.icon));
  }
}
