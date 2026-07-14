import { invoke } from "@tauri-apps/api/core";

export interface PackageFile {
  path: string;
  content: string;
}

export type IssueAction =
  | { kind: "create"; marker: string; title: string; body: string; state: string; labels: string[] }
  | { kind: "update"; number: number; marker: string; title: string; body: string; state: string; labels: string[] }
  | { kind: "close"; number: number; title: string };

export interface SyncPreview {
  /** Opaque, short-lived, one-use authorization for the server-stored preview. */
  preview_id: string;
  project_id: number;
  expires_in_seconds: number;
  issue_actions: IssueAction[];
  file_deletions: string[];
}

export interface SyncResult {
  files_pushed: number;
  issues_applied: number;
  files_deleted: number;
  failures: string[];
}

export function syncPackage(id: number): Promise<PackageFile[]> {
  return invoke<PackageFile[]>("sync_package", { projectId: id });
}
export function syncPushPlanning(id: number): Promise<number> {
  return invoke<number>("sync_push_planning", { projectId: id });
}
export function syncMainPreview(id: number): Promise<SyncPreview> {
  return invoke<SyncPreview>("sync_main_preview", { projectId: id });
}
/** Apply the CONFIRMED server-stored preview by its opaque one-use id. */
export function syncMainApply(id: number, preview: SyncPreview): Promise<SyncResult> {
  return invoke<SyncResult>("sync_main_apply", { projectId: id, previewId: preview.preview_id });
}
