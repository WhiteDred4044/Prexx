export type Mode = "Compress" | "Convert" | "CompressConvert";
export type Unit = "KiB" | "MiB" | "GiB" | "KB" | "MB" | "GB";
export interface Options {
  target: "Quality" | "Cap" | "Delta" | "Percent";
  amount: number; margin: number; unit: Unit; format: string; quality: number;
  max_width: number; keep_metadata: boolean; fps: number; mute: boolean;
  trim_start: number; trim_end: number; cleanup_json: boolean; package_text: boolean;
  audio_bitrate: number; audio_channels: number; audio_copy: boolean; strip_rust_comments: boolean;
  image_width: number | null; image_height: number | null; lock_aspect: boolean;
  conflict: Settings["conflict"] | null; custom_suffix: string | null;
}
export interface Settings {
  language: string; theme: string; compact: boolean; tray: boolean; workers: number;
  output: string; conflict: "Suffix" | "Custom" | "Overwrite" | "Skip"; ffmpeg: string;
  compress_key: string; convert_key: string; mode: { convert_only: boolean; also_convert: boolean };
  filter: string; presets: [string, Options][]; overrides: Record<string, Options>;
  start_with_os: boolean; minimize_to_tray: boolean; memory_budget_mib: number;
  default_options: Options; preserve_tree: boolean; accent: string;
  custom_suffix: string; size_system: string; background: string; glass: boolean;
  glass_opacity: number; glass_blur: number; eco: boolean;
  contrast_lock: boolean;
  custom_themes: { name: string; colors: Record<string, string> }[];
}
export interface FileInfo {
  path: string; name: string; kind: "image" | "video" | "text" | "other"; extension: string;
  bytes: number; width: number | null; height: number | null; preview: string | null; detail: string;
  fps: number | null; duration: number | null;
}
export interface Report {
  input: string; output: string | null; status: string; before: number; after: number;
  elapsed_ms: number; message: string;
}
export interface Entry {
  info: FileInfo; options: Options; relative_dir: string; status: string;
  progress: number; rate: number; report?: Report;
  alsoConvert: boolean; checked?: boolean;
}
export interface Bootstrap { settings: Settings; messages: Record<string, string>; language: string; suspended: boolean; languages: string[]; paths: string[]; shortcut_error?: string | null }
export interface Estimate { original: number; output: number; saved: number; suggested_quality: number }
export type BatchEvent =
  | { type: "started"; index: number }
  | { type: "progress"; index: number; fraction: number; rate: number; overall: number }
  | { type: "finished"; index: number; row: Report }
  | { type: "failed"; index: number; error: string }
  | { type: "complete" };
