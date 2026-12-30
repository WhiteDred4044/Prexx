const paths: Record<string, string> = {
  logo: '<path d="M7 19V5h8a4 4 0 0 1 0 8H7"/><path d="M7 10h8"/>',
  upload: '<path d="M12 16V4m-5 5 5-5 5 5"/><path d="M4 16v4h16v-4"/>',
  folder: '<path d="M3 7a2 2 0 0 1 2-2h5l2 3h7a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>',
  compress: '<path d="m4 8 4 4-4 4m16-8-4 4 4 4M8 5v3m8-3v3M8 16v3m8-3v3"/>',
  convert: '<path d="M4 8h15l-4-4m4 4-4 4M20 16H5l4-4m-4 4 4 4"/>',
  settings: '<path d="m10 3-.7 2.4-2 .9-2.2-1.1-2 3.5 2 1.6v2.4l-2 1.6 2 3.5 2.2-1.1 2 .9L10 20h4l.7-2.4 2-.9 2.2 1.1 2-3.5-2-1.6v-2.4l2-1.6-2-3.5-2.2 1.1-2-.9L14 3z"/><circle cx="12" cy="12" r="3"/>',
  image: '<rect x="3" y="4" width="18" height="16" rx="3"/><circle cx="8" cy="9" r="1.5"/><path d="m4 17 5-5 3 3 3-4 6 6"/>',
  video: '<rect x="3" y="6" width="13" height="12" rx="2"/><path d="m16 10 5-3v10l-5-3"/>',
  text: '<path d="M6 3h8l5 5v13H6zM14 3v6h5M9 13h7m-7 4h7"/>',
  file: '<path d="M6 3h8l5 5v13H6zM14 3v6h5"/>',
  sliders: '<path d="M4 6h9m4 0h3M4 12h3m4 0h9M4 18h10m4 0h2"/><circle cx="15" cy="6" r="2"/><circle cx="9" cy="12" r="2"/><circle cx="16" cy="18" r="2"/>',
  play: '<path d="m8 5 11 7-11 7z"/>',
  pause: '<path d="M8 5v14m8-14v14"/>',
  close: '<path d="m6 6 12 12M18 6 6 18"/>',
  minus: '<path d="M5 12h14"/>',
  square: '<rect x="5" y="5" width="14" height="14" rx="2"/>',
  chevron: '<path d="m7 10 5 5 5-5"/>',
  back: '<path d="m10 5-7 7 7 7m-7-7h17"/>',
  check: '<path d="m5 12 4 4L19 6"/>',
  lock: '<rect x="5" y="10" width="14" height="11" rx="2"/><path d="M8 10V7a4 4 0 0 1 8 0v3"/>',
  clipboard: '<rect x="5" y="5" width="14" height="16" rx="2"/><path d="M9 5V3h6v2"/>',
  layers: '<path d="m3 8 9-5 9 5-9 5zM3 12l9 5 9-5M3 16l9 5 9-5"/>',
};
export function icon(name: string, size = 20): string {
  return '<svg aria-hidden="true" width="' + size + '" height="' + size +
    '" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">' +
    (paths[name] ?? paths.file) + '</svg>';
}
