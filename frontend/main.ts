import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { icon } from "./icons";
import type { BatchEvent, Bootstrap, Entry, Estimate, FileInfo, Mode, Options, Settings, Unit } from "./types";
import "./styles.css";

const root = document.querySelector<HTMLDivElement>("#app")!;
let settings: Settings;
let messages: Record<string, string> = {};
let languages: string[] = [];
let entries: Entry[] = [];
let selected = -1;
let page: "workspace" | "settings" = "workspace";
let running = false;
let paused = false;
let error = "";
let estimate: Estimate | null = null;
let estimateVersion = 0;
let inspectVersion = 0;
let estimateTimer = 0;
let saveTimer = 0;
let jobIndexes: number[] = [];
let startedAt = 0;
let hidden = false;
let queueFilter = "";
let diagnosticsText = "";
let logText = "";
let logFilter = "";
let presetName = "";
let presetIndex = 0;
let dryRun = false;
const t = (key: string) => messages[key] ?? key;
const esc = (s: unknown) => String(s ?? "").replace(/[&<>"']/g, c =>
  ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c] ?? c));
const tr = (key: string) => esc(t(key));
const current = () => entries[selected];
const clone = <T>(v: T): T => structuredClone(v);
const mode = (): Mode => settings.mode.convert_only ? "Convert" : settings.mode.also_convert ? "CompressConvert" : "Compress";
const units: Record<Unit, number> = { KiB: 1024, MiB: 1048576, GiB: 1073741824 };
function size(bytes: number): string {
  const n = Math.max(0, bytes);
  if (n >= units.GiB) return (n / units.GiB).toFixed(2) + " GiB";
  if (n >= units.MiB) return (n / units.MiB).toFixed(2) + " MiB";
  return (n / units.KiB).toFixed(1) + " KiB";
}
function button(action: string, label: string, glyph: string, cls = "", extra = ""): string {
  return '<button type="button" class="btn ' + cls + '" data-action="' + action + '" ' + extra + '>' +
    icon(glyph, 18) + '<span>' + tr(label) + '</span></button>';
}
function check(field: string, label: string, value: boolean): string {
  return '<label class="check"><input type="checkbox" data-field="' + field + '"' + (value ? " checked" : "") +
    '><span class="switch"></span><span>' + tr(label) + '</span></label>';
}
function num(field: string, label: string, value: number | string, min: number, max: number, disabled = false, step = "1"): string {
  return '<label class="field"><span>' + tr(label) + '</span><input type="number" data-field="' + field +
    '" value="' + esc(value) + '" min="' + min + '" max="' + max + '" step="' + step + '"' + (disabled ? " disabled" : "") + '></label>';
}
function selectField(field: string, label: string, value: string, values: [string, string][]): string {
  return '<label class="field"><span>' + tr(label) + '</span><select data-field="' + field + '">' +
    values.map(([v, text]) => '<option value="' + esc(v) + '"' + (v === value ? " selected" : "") + '>' + esc(text) + '</option>').join("") +
    '</select></label>';
}
function titlebar(): string {
  return '<header class="titlebar"><div class="brand" data-drag><span class="brand-mark">' + icon("logo", 23) +
    '</span><strong>Prexx</strong><span class="local-pill"><i></i>' + tr("local") + '</span></div>' +
    '<div class="title-drag" data-drag></div><div class="window-controls">' +
    [["minimize", "minus", "minimize_window"], ["maximize", "square", "maximize_window"], ["close", "close", "close_window"]]
      .map(([a, i, l]) => '<button class="window-btn ' + a + '" data-action="window-' + a + '" title="' + tr(l) + '" aria-label="' + tr(l) + '">' + icon(i, 16) + '</button>').join("") +
    '</div></header>';
}
function navigation(): string {
  return '<nav class="navigation"><div class="nav-tabs">' +
    button("compress", "compress", "compress", page === "workspace" && !settings.mode.convert_only ? "active" : "") +
    button("convert", "convert", "convert", page === "workspace" && settings.mode.convert_only ? "active" : "") +
    '</div>' + button("settings", "settings", "settings", page === "settings" ? "active" : "quiet") + '</nav>';
}
function dropCard(): string {
  return '<div class="drop-card" role="button" tabindex="0" data-action="browse" aria-label="' + tr("browse_files") + '">' +
    '<div class="drop-icon">' + icon("upload", 27) + '</div><div class="drop-copy"><strong>' + tr("drop_title") +
    '</strong><span>' + tr("click_browse") + '</span></div><div class="drop-actions">' +
    button("folder", "browse_folder", "folder", "secondary") +
    '<button class="icon-btn" data-action="paste" title="' + tr("paste") + '" aria-label="' + tr("paste") + '">' + icon("clipboard", 19) + '</button></div></div>';
}
function qualityControl(o: Options): string {
  const stops: [number, string][] = [[100, "max"], [90, "high"], [75, "balanced"], [45, "compact_quality"]];
  const target = o.target === "Cap" ? o.amount : "";
  return '<section class="section"><div class="section-heading"><span class="section-icon">' + icon("compress", 19) +
    '</span><h3>' + tr("quality_slider") + '</h3><span class="value-chip" id="quality-value">' + o.quality + '</span></div>' +
    '<input class="quality-range" type="range" min="45" max="100" step="1" value="' + o.quality + '" data-field="quality" aria-label="' + tr("quality_slider") + '">' +
    '<div class="stops">' + stops.slice().reverse().map(([v, k]) => '<button data-action="quality-stop" data-value="' + v + '">' + tr(k) + '</button>').join("") + '</div>' +
    '<div class="target-row"><label class="field grow"><span>' + tr("target_size") + ' <small>' + tr("optional") + '</small></span>' +
    '<input type="number" data-field="target" min="0.001" step="any" value="' + esc(target) + '" placeholder="—"></label>' +
    selectField("unit", "size", o.unit, [["KiB", "KiB"], ["MiB", "MiB"], ["GiB", "GiB"]]) + '</div>' +
    '<div class="estimate"><span>' + tr("estimate") + '</span><strong id="estimate-value">' + estimateText() + '</strong></div></section>';
}
function estimateText(): string {
  if (!estimate) return "—";
  return esc("~" + size(estimate.original) + " → ~" + size(estimate.output) + " (−" + size(estimate.saved) + ")");
}
function typeControls(e: Entry): string {
  const o = e.options;
  if (e.info.kind === "image" || e.info.kind === "video") {
    const image = e.info.kind === "image";
    const keep = image ? o.image_width === null : o.max_width === 0;
    const w = image ? o.image_width ?? e.info.width ?? "" : o.max_width || e.info.width || "";
    const h = o.image_height ?? e.info.height ?? "";
    return '<section class="section"><div class="section-heading"><span class="section-icon">' + icon(image ? "image" : "video", 19) +
      '</span><h3>' + tr(image ? "image_options" : "video_options") + '</h3></div>' +
      check("keep_size", "keep_size", keep) + '<div class="field-grid">' +
      num(image ? "image_width" : "max_width", "width_label", w, 1, 16384, keep) +
      (image ? num("image_height", "height_label", h, 1, 16384, keep) : "") + '</div>' +
      (image ? check("lock_aspect", "lock_ratio", o.lock_aspect) :
        check("original_fps", "original_fps", o.fps === 0) +
        num("fps", "frame_rate", o.fps || "", 1, 240, o.fps === 0, "0.01") +
        check("mute", "mute", o.mute) + check("audio_copy", "audio_copy", o.audio_copy) +
        (!o.mute && !o.audio_copy ? '<div class="field-grid">' +
          num("audio_bitrate", "audio_rate", o.audio_bitrate, 16, 512) +
          num("audio_channels", "channel_count", o.audio_channels || 2, 1, 8, o.audio_channels === 0) + '</div>' +
          check("original_channels", "original_channels", o.audio_channels === 0) : "") +
        check("trim", "trim", o.trim_end > 0) + (o.trim_end > 0 ? '<div class="field-grid">' +
          num("trim_start", "start", o.trim_start, 0, 86400, false, "0.01") +
          num("trim_end", "end", o.trim_end, 0.01, 86400, false, "0.01") + '</div>' : "")) +
      check("keep_metadata", "metadata", o.keep_metadata) + '</section>';
  }
  if (e.info.kind === "text") {
    return '<section class="section"><div class="section-heading"><span class="section-icon">' + icon("text", 19) +
      '</span><h3>' + tr("text_options") + '</h3></div>' +
      (e.info.extension === "json" ? check("cleanup_json", "cleanup", o.cleanup_json) : "") +
      (e.info.extension === "rs" ? check("strip_rust_comments", "rust_comments", o.strip_rust_comments) : "") +
      check("package_text", "package", o.package_text) + '</section>';
  }
  return "";
}
function conversion(e: Entry): string {
  const only = settings.mode.convert_only;
  const formats = e.info.kind === "image" ? ["jpg", "png", "webp", "bmp", "tiff"] :
    e.info.kind === "video" ? ["mp4", "mkv", "webm", "mov"] : [];
  if (!formats.length) return only ? '<section class="section"><span class="hint">' + tr("no_conversion") + '</span></section>' : "";
  const toggle = only ? "" : check("also_convert", "also_convert", settings.mode.also_convert);
  const show = only || settings.mode.also_convert;
  return '<section class="section"><div class="section-heading"><span class="section-icon">' + icon("convert", 19) +
    '</span><h3>' + tr("conversion") + '</h3></div>' + toggle +
    (show ? selectField("format", "format", oFormat(e), [["", t("format_original")], ...formats.map(f => [f, f.toUpperCase()] as [string, string])]) +
      '<span class="hint">' + icon("convert", 14) + tr(only && e.info.kind === "video" ? "stream_copy_note" : "reencode_short") + '</span>' : "") + '</section>';
}
function chooseConversion(e: Entry): void {
  const formats = e.info.kind === "image" ? ["png", "jpg", "webp", "tiff", "bmp"] :
    e.info.kind === "video" ? ["mp4", "mkv", "webm", "mov"] : [];
  const original = e.info.extension === "jpeg" ? "jpg" : e.info.extension;
  if (!e.options.format || e.options.format === original)
    e.options.format = formats.find(f => f !== original) ?? "";
}
function oFormat(e: Entry): string { return e.options.format; }
function workspace(): string {
  const e = current();
  const options = e ? '<div class="selected-head"><div class="file-thumb">' +
    (e.info.preview && !hidden ? '<img src="' + esc(e.info.preview) + '" alt="">' : icon(e.info.kind === "text" ? "text" : e.info.kind, 25)) +
    '</div><div class="selected-meta"><span class="eyebrow">' + tr("selected_file") + '</span><strong>' + esc(e.info.name) +
    '</strong><span>' + esc(size(e.info.bytes)) + (e.info.width && e.info.height ? " · " + e.info.width + " × " + e.info.height : "") +
    '</span></div></div>' +
    (!settings.mode.convert_only && (e.info.kind === "image" || e.info.kind === "video") ? qualityControl(e.options) : "") +
    (!settings.mode.convert_only ? typeControls(e) : "") + conversion(e) :
    '<div class="empty-workspace"><div class="empty-icon">' + icon("sliders", 28) + '</div><h3>' + tr("processing") +
    '</h3><span>' + tr("select_file") + '</span></div>';
  return '<main class="main"><div class="page-heading"><div><span class="eyebrow">' + tr("local_only") +
    '</span><h1>' + tr("workspace") + '</h1></div><span class="privacy-badge">' + icon("lock", 14) + tr("local") + '</span></div>' +
    '<div class="workspace-grid"><div class="work-column">' + dropCard() +
    '<article class="panel options-panel"><div class="panel-title">' + icon("sliders", 20) + '<h2>' + tr("processing") +
    '</h2></div>' + options + '</article></div>' + queuePanel() + '</div></main>';
}
function queuePanel(): string {
  const rows = entries.map((e, i) => '<div class="queue-row ' + (selected === i ? "selected" : "") + '" data-search="' + esc(e.info.name.toLocaleLowerCase()) + '"' +
    (e.info.name.toLocaleLowerCase().includes(queueFilter.toLocaleLowerCase()) ? "" : " hidden") + '>' +
    '<button class="queue-select" data-action="select" data-index="' + i + '"><span class="queue-icon">' +
    icon(e.info.kind === "text" ? "text" : e.info.kind, 19) + '</span><span class="queue-name"><strong>' + esc(e.info.name) +
    '</strong><small>' + esc(size(e.info.bytes)) + '</small></span></button>' +
    '<button class="icon-btn remove" data-action="remove" data-index="' + i + '" aria-label="' + tr("remove") + '">' + icon("close", 15) + '</button>' +
    '<div class="row-status ' + esc(e.status) + '">' + tr(e.status) + (e.status === "running" ? " · " + Math.round(e.progress * 100) + "%" : "") + '</div></div>').join("");
  return '<aside class="panel queue-panel"><div class="panel-title">' + icon("layers", 20) + '<h2>' + tr("queue") +
    '</h2><span class="count">' + entries.length + '</span></div>' +
    (entries.length ? '<div class="queue-search"><input type="search" data-queue-search value="' + esc(queueFilter) +
      '" placeholder="' + tr("search") + '" aria-label="' + tr("search") + '"></div>' : "") + '<div class="queue-list">' +
    (rows || '<div class="queue-empty">' + icon("file", 25) + '<span>' + tr("empty_queue") + '</span></div>') +
    '</div>' + batchSummary() + '<div class="queue-footer">' +
    (!running && entries.length ? '<label class="check"><input type="checkbox" data-dry-run' + (dryRun ? " checked" : "") +
      '><span class="switch"></span><span>' + tr("dry_run") + '</span></label>' : "") + (running ?
      button(paused ? "resume" : "pause", paused ? "resume" : "pause", paused ? "play" : "pause", "secondary") +
      button("cancel", "stop_batch", "close", "secondary") :
      button("start", "start_batch", "play", "primary", entries.some(e => ["queued", "failed", "blocked"].includes(e.status)) ? "" : "disabled")) +
    (entries.length && !running ? button("clear", "clear", "close", "quiet") : "") +
    (entries.some(e => e.report) ? button("report", "report", "text", "quiet") +
      button("copy-report", "copy_report", "clipboard", "quiet") : "") +
    (entries.some(e => e.report?.output) ? button("open-output", "open_output", "folder", "quiet") : "") + '</div></aside>';
}
function batchSummary(): string {
  const reports = entries.flatMap(e => e.report ? [e.report] : []);
  if (!running && !reports.length) return "";
  const before = reports.reduce((n, r) => n + r.before, 0);
  const after = reports.reduce((n, r) => n + r.after, 0);
  const progress = entries.length ? entries.reduce((n, e) => n + e.progress, 0) / entries.length : 0;
  const rate = entries.reduce((n, e) => n + (e.status === "running" ? e.rate : 0), 0);
  const elapsed = Math.max(0, (Date.now() - startedAt) / 1000);
  const remaining = progress > 0 ? Math.round(elapsed * (1 - progress) / progress) : 0;
  return '<div class="batch-summary"><div class="summary-line"><strong>' + tr(running ? "progress" : "summary") +
    '</strong><span>' + Math.round(progress * 100) + '%</span></div><progress max="1" value="' + progress + '"></progress>' +
    (running ? '<div class="summary-line"><span>' + (rate / units.MiB).toFixed(1) + ' MiB/s</span><span>' +
      tr("eta") + ' · ' + remaining + ' s</span></div>' : "") +
    (reports.length ? '<div class="summary-line"><span>' + tr("saved") + '</span><strong>' +
      esc(size(Math.max(0, before - after))) + ' · ' + (before ? Math.max(0, (before - after) / before * 100).toFixed(1) : "0") + '%</strong></div>' : "") + '</div>';
}
function settingField(key: keyof Settings, label: string, value: string): string {
  return '<label class="field"><span>' + tr(label) + '</span><input data-setting="' + key + '" value="' + esc(value) + '"></label>';
}
function settingCheck(key: keyof Settings, label: string, value: boolean): string {
  return '<label class="check"><input type="checkbox" data-setting="' + key + '"' + (value ? " checked" : "") +
    '><span class="switch"></span><span>' + tr(label) + '</span></label>';
}
function settingsPage(): string {
  const themes = [["Dark", "dark"], ["Light", "light"], ["High Contrast", "contrast"], ["Nord / Slate", "nord"], ["Terminal / Amber", "amber"], ["System", "system"]];
  const themeButtons = themes.map(([v, k]) => '<button class="theme-choice ' + (settings.theme === v ? "chosen" : "") +
    '" data-action="theme" data-value="' + esc(v) + '"><span class="swatch swatch-' + k + '"></span>' + tr(k) + '</button>').join("");
  return '<main class="main settings-page"><div class="page-heading"><div><span class="eyebrow">' + tr("general") +
    '</span><h1>' + tr("settings") + '</h1></div>' + button("back", "back", "back", "secondary") + '</div>' +
    '<div class="settings-grid"><article class="panel settings-card"><div class="panel-title">' + icon("settings") +
    '<h2>' + tr("appearance") + '</h2></div><div class="section">' +
    '<label class="field"><span>' + tr("language") + '</span><select data-setting="language">' +
    [["", t("system")], ...languages.map(l => [l, l === "en" ? "English" : l === "pl" ? "Polski" : l])].map(([v, label]) =>
      '<option value="' + esc(v) + '"' + (settings.language === v ? " selected" : "") + '>' + esc(label) + '</option>').join("") +
    '</select></label><div class="field-label">' + tr("theme") + '</div><div class="theme-grid">' + themeButtons + '</div>' +
    '<label class="field"><span>' + tr("accent") + '</span><select data-setting="accent">' +
    [["Blue", "blue"], ["Teal", "teal"], ["Violet", "violet"], ["Rose", "rose"]].map(([v, k]) =>
      '<option value="' + v + '"' + (settings.accent === v ? " selected" : "") + '>' + tr(k) + '</option>').join("") +
    '</select></label>' +
    settingCheck("compact", "compact", settings.compact) + '</div></article>' +
    '<article class="panel settings-card"><div class="panel-title">' + icon("folder") + '<h2>' + tr("general") +
    '</h2></div><div class="section">' + settingField("output", "output", settings.output) +
    button("output-folder", "browse", "folder", "secondary") +
    '<label class="field"><span>' + tr("conflict") + '</span><select data-setting="conflict">' +
    [["Suffix", "rename"], ["Overwrite", "overwrite"], ["Skip", "skip"]].map(([v, k]) =>
      '<option value="' + v + '"' + (settings.conflict === v ? " selected" : "") + '>' + tr(k) + '</option>').join("") +
    '</select></label>' + settingCheck("preserve_tree", "tree", settings.preserve_tree) +
    settingCheck("tray", "tray", settings.tray) + settingCheck("minimize_to_tray", "minimize", settings.minimize_to_tray) +
    (navigator.platform.includes("Win") ? settingCheck("start_with_os", "startup", settings.start_with_os) : "") +
    '</div></article><article class="panel settings-card"><details><summary>' + icon("sliders") + tr("advanced") +
    icon("chevron", 16) + '</summary><div class="section">' +
    settingField("compress_key", "compress", settings.compress_key) + settingField("convert_key", "convert", settings.convert_key) +
    num("workers", "workers", settings.workers, 1, 16) + num("memory_budget_mib", "memory", settings.memory_budget_mib, 256, 8192) +
    settingField("ffmpeg", "ffmpeg", settings.ffmpeg) + button("ffmpeg-file", "browse", "folder", "secondary") +
    presetControls() +
    button("diagnostics", "diagnostics", "sliders", "secondary") +
    (diagnosticsText ? '<pre class="diagnostic-output">' + esc(diagnosticsText) + '</pre>' : "") +
    button("logs", "logs", "text", "secondary") +
    (logText ? '<input type="search" data-log-filter value="' + esc(logFilter) + '" placeholder="' + tr("filter_logs") +
      '" aria-label="' + tr("filter_logs") + '"><pre class="diagnostic-output" id="log-output">' + esc(filteredLogs()) + '</pre>' : "") +
    '</div></details></article></div></main>';
}
function presetControls(): string {
  return '<div class="preset-controls"><h3>' + tr("preset") + '</h3>' +
    '<label class="field"><span>' + tr("preset_name") + '</span><input data-preset-name value="' + esc(presetName) + '"></label>' +
    button("preset-save", "save_preset", "check", "secondary") +
    (settings.presets.length ? '<label class="field"><span>' + tr("preset") + '</span><select data-preset-index>' +
      settings.presets.map(([name], i) => '<option value="' + i + '"' + (i === presetIndex ? " selected" : "") + '>' + esc(name) + '</option>').join("") +
      '</select></label><div class="preset-actions">' + button("preset-load", "load", "sliders", "secondary") +
      button("preset-delete", "remove", "close", "quiet") + '</div>' : "") +
    '<div class="preset-actions">' + button("preset-import", "import", "folder", "secondary") +
    button("preset-export", "export", "folder", "secondary") + '</div></div>';
}
function filteredLogs(): string {
  return logText.split("\n").filter(line => line.toLocaleLowerCase().includes(logFilter.toLocaleLowerCase())).join("\n");
}
function render(): void {
  if (!settings) return;
  const advancedOpen = root.querySelector("details")?.open ?? false;
  document.documentElement.dataset.theme = ({
    "Dark": "dark", "Light": "light", "High Contrast": "contrast", "Nord / Slate": "nord",
    "Terminal / Amber": "amber", "System": "system"
  } as Record<string, string>)[settings.theme] ?? "dark";
  document.documentElement.dataset.density = settings.compact ? "compact" : "comfortable";
  document.documentElement.dataset.accent = settings.accent === "Blue" ? "default" : settings.accent.toLowerCase();
  document.documentElement.lang = settings.language || "en";
  root.innerHTML = titlebar() + navigation() +
    (error ? '<div class="error-bar" role="alert"><span>' + esc(error) + '</span><button class="icon-btn" data-action="dismiss" aria-label="' + tr("close") + '">' + icon("close", 16) + '</button></div>' : "") +
    (page === "settings" ? settingsPage() : workspace());
  const details = root.querySelector("details");
  if (details) details.open = advancedOpen;
}
let saveChain: Promise<unknown> = Promise.resolve();
function persist(): void {
  window.clearTimeout(saveTimer);
  saveTimer = window.setTimeout(() => {
    const snapshot = clone(settings);
    saveChain = saveChain.then(() => invoke("update_settings", { config: snapshot })).catch(showError);
  }, 250);
}
function showError(e: unknown): void {
  const raw = String(e);
  const code = raw.match(/E_[A-Z_]+/)?.[0];
  error = code && messages[code] ? t(code) + " · " + raw : raw;
  render();
}
function saveOptions(): void {
  const e = current();
  if (e) settings.overrides[e.info.path] = clone(e.options);
  persist();
}
function requestEstimate(source: "normal" | "target" | "quality" = "normal"): void {
  window.clearTimeout(estimateTimer);
  const version = ++estimateVersion;
  const e = current();
  if (!e || settings.mode.convert_only) { estimate = null; return; }
  estimateTimer = window.setTimeout(async () => {
    try {
      const options = clone(e.options);
      if (source === "quality" && options.target === "Cap") options.target = "Quality";
      const result = await invoke<Estimate>("estimate", { path: e.info.path, options });
      if (version !== estimateVersion || current() !== e) return;
      estimate = result;
      if (source === "target" && e.options.target === "Cap") {
        e.options.quality = result.suggested_quality;
        const slider = root.querySelector<HTMLInputElement>('[data-field="quality"]');
        if (slider) slider.value = String(e.options.quality);
        const chip = root.querySelector("#quality-value");
        if (chip) chip.textContent = String(e.options.quality);
        saveOptions();
        requestEstimate();
      }
      if (source === "quality" && e.options.target === "Cap") {
        e.options.amount = result.output / units[e.options.unit];
        const target = root.querySelector<HTMLInputElement>('[data-field="target"]');
        if (target) target.value = String(Number(e.options.amount.toPrecision(4)));
        saveOptions();
      }
      const label = root.querySelector("#estimate-value");
      if (label) label.textContent = "~" + size(result.original) + " → ~" + size(result.output) + " (−" + size(result.saved) + ")";
    } catch (e) { if (version === estimateVersion) console.error(e); }
  }, 100);
}
async function select(index: number): Promise<void> {
  if (!entries[index]) return;
  for (const e of entries) e.info.preview = null;
  selected = index; estimate = null; page = "workspace";
  const e = current(); const version = ++inspectVersion;
  render(); requestEstimate();
  try {
    const info = await invoke<FileInfo>("inspect_file", { path: e.info.path });
    if (version !== inspectVersion || current() !== e) return;
    if (!hidden) e.info = info;
    render(); requestEstimate();
  } catch (err) { showError(err); }
}
function parent(path: string): string { return path.replace(/[\\/][^\\/]*$/, ""); }
function relativeDir(path: string, roots: string[]): string {
  const normalized = path.replace(/\\/g, "/");
  for (const rootPath of roots) {
    const r = rootPath.replace(/\\/g, "/").replace(/\/$/, "");
    if (normalized.startsWith(r + "/")) {
      const base = parent(r);
      const dir = parent(normalized);
      return dir.startsWith(base + "/") ? dir.slice(base.length + 1) : "";
    }
  }
  return "";
}
async function addPaths(paths: string[]): Promise<void> {
  if (!paths.length || running) return;
  try {
    const files = await invoke<string[]>("collect_files", { paths });
    const fresh = files.filter(p => !entries.some(e => e.info.path === p));
    const summaries = await invoke<FileInfo[]>("summarize_files", { paths: fresh });
    const first = entries.length;
    for (const info of summaries) {
      entries.push({ info, options: clone(settings.overrides[info.path] ?? settings.default_options),
        relative_dir: relativeDir(info.path, paths), status: "queued", progress: 0, rate: 0 });
      if (settings.mode.convert_only) chooseConversion(entries[entries.length - 1]);
    }
    if (entries.length > first) await select(first);
  } catch (e) { showError(e); }
}
async function start(): Promise<void> {
  if (running) return;
  jobIndexes = entries.map((e, i) => ["queued", "failed", "blocked"].includes(e.status) ? i : -1).filter(i => i >= 0);
  if (!jobIndexes.length) return;
  const jobs = jobIndexes.map(i => {
    const e = entries[i]; e.status = "queued"; e.progress = 0;
    return { path: e.info.path, options: e.options, relative_dir: e.relative_dir };
  });
  running = true; paused = false; startedAt = Date.now(); error = ""; render();
  try { await invoke("start_batch", { jobs, mode: mode(), dryRun }); }
  catch (e) { running = false; showError(e); }
}
function batchEvent(event: BatchEvent): void {
  if (event.type === "complete") { running = false; paused = false; render(); return; }
  const e = entries[jobIndexes[event.index]];
  if (!e) return;
  if (event.type === "started") e.status = "running";
  if (event.type === "progress") { e.progress = event.fraction; e.rate = event.rate; }
  if (event.type === "finished") { e.report = event.row; e.status = event.row.status.toLowerCase(); e.progress = 1; }
  if (event.type === "failed") {
    e.status = event.error.startsWith("E_TOOL") || event.error.startsWith("E_FORMAT") ? "blocked" : "failed";
    const code = event.error.split(":")[0];
    error = (messages[code] ?? code) + " · " + event.error;
  }
  render();
}
async function action(name: string, element: HTMLElement): Promise<void> {
  const e = current();
  try {
    if (name.startsWith("window-")) { await invoke("window_action", { action: name.slice(7) }); return; }
    if (name === "browse" || name === "folder") {
      const paths = await invoke<string[]>("pick_files", { folder: name === "folder" }); await addPaths(paths); return;
    }
    if (name === "paste") { await addPaths(await invoke<string[]>("paste_files")); return; }
    if (name === "compress" || name === "convert") {
      page = "workspace"; settings.mode.convert_only = name === "convert";
      if (settings.mode.convert_only) for (const entry of entries) chooseConversion(entry);
      render(); persist(); requestEstimate(); return;
    }
    if (name === "settings" || name === "back") { page = name === "settings" ? "settings" : "workspace"; render(); return; }
    if (name === "select") { await select(Number(element.dataset.index)); return; }
    if (name === "remove" && !running) {
      const index = Number(element.dataset.index); entries.splice(index, 1);
      selected = -1; ++inspectVersion;
      if (entries.length) await select(Math.min(index, entries.length - 1)); else { estimate = null; render(); }
      return;
    }
    if (name === "clear" && !running) { entries = []; selected = -1; estimate = null; ++inspectVersion; render(); return; }
    if (name === "quality-stop" && e) { e.options.quality = Number(element.dataset.value); saveOptions(); render(); requestEstimate("quality"); return; }
    if (name === "start") { await start(); return; }
    if (name === "pause" || name === "resume" || name === "cancel") {
      await invoke("control_batch", { action: name }); paused = name === "pause"; render(); return;
    }
    if (name === "report") { await invoke("export_report", { rows: entries.flatMap(x => x.report ? [x.report] : []) }); return; }
    if (name === "copy-report") { await invoke("copy_report", { rows: entries.flatMap(x => x.report ? [x.report] : []) }); return; }
    if (name === "open-output") {
      const output = entries.find(x => x.report?.output)?.report?.output;
      if (output) await invoke("open_folder", { path: parent(output) });
      return;
    }
    if (name === "diagnostics") {
      const d = await invoke<{ cores: number; tools: { name: string; path: string | null; version: string | null }[];
        disks: { path: string; available: number | null }[] }>("diagnostics", { paths: e ? [e.info.path] : [] });
      diagnosticsText = t("cores") + ": " + d.cores + "\n" +
        d.tools.map(x => x.name + ": " + (x.version ?? t("missing")) + (x.path ? "\n" + x.path : "")).join("\n") +
        "\n" + d.disks.map(x => x.path + ": " + (x.available === null ? "—" : size(x.available))).join("\n");
      render(); return;
    }
    if (name === "logs") { logText = await invoke<string>("read_logs") || t("empty_logs"); render(); return; }
    if (name === "preset-save") {
      const label = presetName.trim();
      if (!label) return;
      const value = clone(e?.options ?? settings.default_options);
      const index = settings.presets.findIndex(([n]) => n === label);
      if (index >= 0) { settings.presets[index] = [label, value]; presetIndex = index; }
      else { settings.presets.push([label, value]); presetIndex = settings.presets.length - 1; }
      presetName = ""; persist(); render(); return;
    }
    if (name === "preset-load") {
      const preset = settings.presets[presetIndex];
      if (preset) {
        if (e) { e.options = clone(preset[1]); saveOptions(); }
        else { settings.default_options = clone(preset[1]); persist(); }
        requestEstimate(); render();
      }
      return;
    }
    if (name === "preset-delete") {
      settings.presets.splice(presetIndex, 1); presetIndex = 0; persist(); render(); return;
    }
    if (name === "preset-import" || name === "preset-export") {
      const values = await invoke<[string, Options][] | null>("exchange_presets", {
        presets: settings.presets, import: name === "preset-import"
      });
      if (values) { settings.presets = values; presetIndex = 0; persist(); render(); }
      return;
    }
    if (name === "theme") { settings.theme = element.dataset.value ?? "Dark"; render(); persist(); return; }
    if (name === "output-folder") {
      const paths = await invoke<string[]>("pick_files", { folder: true });
      if (paths[0]) { settings.output = paths[0]; render(); persist(); } return;
    }
    if (name === "ffmpeg-file") {
      const paths = await invoke<string[]>("pick_files", { folder: false });
      if (paths[0]) { settings.ffmpeg = paths[0]; render(); persist(); } return;
    }
    if (name === "dismiss") { error = ""; render(); }
  } catch (err) { showError(err); }
}
function fieldInput(input: HTMLInputElement | HTMLSelectElement, commit: boolean): void {
  const field = input.dataset.field;
  const setting = input.dataset.setting ?? (page === "settings" ? field : undefined);
  const value = input instanceof HTMLInputElement && input.type === "checkbox" ? input.checked : input.value;
  if (setting) {
    const target = settings as unknown as Record<string, unknown>;
    target[setting] = input instanceof HTMLInputElement && input.type === "number" ? Number(value) : value;
    if (setting === "language" && commit) {
      invoke<Record<string, string>>("translations", { language: String(value) }).then(m => {
        messages = m; render(); persist();
      }).catch(showError);
    } else { persist(); if (commit && (input.type === "checkbox" || input instanceof HTMLSelectElement)) render(); }
    return;
  }
  const e = current();
  if (!field || !e) return;
  const o = e.options;
  switch (field) {
    case "quality":
      o.quality = Number(value);
      { const chip = root.querySelector("#quality-value"); if (chip) chip.textContent = String(value); }
      saveOptions(); requestEstimate("quality"); return;
    case "target":
      if (String(value) && Number(value) > 0) { o.target = "Cap"; o.amount = Number(value); o.margin = 1; }
      else { o.target = "Quality"; }
      saveOptions(); requestEstimate("target"); return;
    case "unit": {
      const old = units[o.unit]; o.unit = value as Unit;
      if (o.target === "Cap") o.amount = o.amount * old / units[o.unit];
      saveOptions(); render(); requestEstimate("target"); return;
    }
    case "also_convert": settings.mode.also_convert = Boolean(value); persist(); render(); return;
    case "keep_size":
      if (e.info.kind === "image") {
        o.image_width = value ? null : e.info.width ?? 1;
        o.image_height = value ? null : e.info.height ?? 1;
      } else o.max_width = value ? 0 : e.info.width ?? 1920;
      break;
    case "original_fps": o.fps = value ? 0 : e.info.fps ?? 30; break;
    case "original_channels": o.audio_channels = value ? 0 : 2; break;
    case "trim": o.trim_start = 0; o.trim_end = value ? e.info.duration ?? 1 : 0; break;
    case "image_width":
      o.image_width = Math.max(1, Number(value));
      if (o.lock_aspect && e.info.width && e.info.height) o.image_height = Math.max(1, Math.round(o.image_width * e.info.height / e.info.width));
      break;
    case "image_height":
      o.image_height = Math.max(1, Number(value));
      if (o.lock_aspect && e.info.width && e.info.height) o.image_width = Math.max(1, Math.round(o.image_height * e.info.width / e.info.height));
      break;
    case "format": o.format = String(value); break;
    case "lock_aspect": case "keep_metadata": case "mute": case "audio_copy":
    case "cleanup_json": case "package_text": case "strip_rust_comments": {
      const target = o as unknown as Record<string, unknown>; target[field] = Boolean(value); break;
    }
    case "max_width": case "fps": case "audio_bitrate": case "audio_channels": case "trim_start": case "trim_end": o[field] = Number(value); break;
    default: return;
  }
  saveOptions(); requestEstimate();
  if (commit) render();
}
root.addEventListener("click", event => {
  const target = event.target as HTMLElement;
  const actionElement = target.closest<HTMLElement>("[data-action]");
  if (!actionElement || (actionElement instanceof HTMLButtonElement && actionElement.disabled)) return;
  event.stopPropagation();
  void action(actionElement.dataset.action ?? "", actionElement);
});
root.addEventListener("input", event => {
  const input = event.target;
  if (input instanceof HTMLInputElement && input.hasAttribute("data-preset-name")) { presetName = input.value; return; }
  if (input instanceof HTMLInputElement && input.hasAttribute("data-log-filter")) {
    logFilter = input.value;
    const output = root.querySelector("#log-output");
    if (output) output.textContent = filteredLogs();
    return;
  }
  if (input instanceof HTMLInputElement && input.hasAttribute("data-queue-search")) {
    queueFilter = input.value;
    for (const row of root.querySelectorAll<HTMLElement>("[data-search]"))
      row.hidden = !(row.dataset.search ?? "").includes(queueFilter.toLocaleLowerCase());
    return;
  }
  if (input instanceof HTMLInputElement && input.type !== "checkbox") fieldInput(input, false);
});
root.addEventListener("change", event => {
  const input = event.target;
  if (input instanceof HTMLInputElement && input.hasAttribute("data-dry-run")) { dryRun = input.checked; return; }
  if (input instanceof HTMLSelectElement && input.hasAttribute("data-preset-index")) { presetIndex = Number(input.value); return; }
  if (input instanceof HTMLInputElement || input instanceof HTMLSelectElement) fieldInput(input, true);
});
root.addEventListener("pointerdown", event => {
  if (event.button === 0 && (event.target as HTMLElement).closest("[data-drag]")) {
    void invoke("window_action", { action: "drag" }).catch(showError);
  }
});
root.addEventListener("keydown", event => {
  const target = event.target as HTMLElement;
  if ((event.key === "Enter" || event.key === " ") && target.matches(".drop-card")) {
    event.preventDefault(); void action("browse", target);
  }
});
async function init(): Promise<void> {
  await listen<BatchEvent>("batch-event", e => batchEvent(e.payload));
  await listen<string[]>("files-dropped", e => { void addPaths(e.payload); });
  await listen<{ mode: "compress" | "convert"; paths: string[] }>("open-action", async e => {
    page = "workspace"; settings.mode.convert_only = e.payload.mode === "convert";
    if (settings.mode.convert_only) for (const entry of entries) chooseConversion(entry);
    await addPaths(e.payload.paths); render(); requestEstimate(); persist();
  });
  await listen("workspace-hidden", () => {
    hidden = true; ++inspectVersion;
    for (const e of entries) e.info.preview = null;
    render();
  });
  await listen("workspace-visible", () => { hidden = false; if (selected >= 0) void select(selected); });
  const boot = await invoke<Bootstrap>("bootstrap");
  settings = boot.settings; messages = boot.messages; languages = boot.languages;
  render(); await addPaths(boot.paths);
}
void init().catch(err => { root.textContent = String(err); });
