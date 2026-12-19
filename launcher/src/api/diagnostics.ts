import { invoke } from '@tauri-apps/api/core'
import type { Config, LogLine, ProcessStatus } from '../types'

export interface Crash {
  id: string
  /** Unsigned process status, or null when the OS supplied no exit code. */
  exitCode: number | null
  faultingModule: string | null
  likelyCause: string
  nextSteps: string[]
  confidence: 'likely' | 'unknown'
}

/** What changed since the crash guard saved the settings that worked. */
export interface GuardSince {
  /** Seconds since 1970. */
  started: number
  /** The release then and now, when they differ. */
  version: [string, string] | null
  modsAdded: string[]
  modsRemoved: string[]
}

/** One setting: a launch option (camelCase) or a settings.ini key. Empty is the default. */
export interface GuardChange {
  key: string
  worked: string
  crashed: string
}

/** The crash guard's offer after repeated crashes (crash_guard.rs). */
export type GuardOffer =
  | { kind: 'turnOn'; crashes: number }
  | { kind: 'nothingSaved'; crashes: number }
  | { kind: 'restore'; crashes: number; since: GuardSince; changes: GuardChange[] }
  | { kind: 'unchanged'; crashes: number; since: GuardSince }

/** Payload of process-status. Only unsuccessful, uncancelled Play exits have a card. */
export interface DiagnosticStatus extends ProcessStatus {
  crash: Crash | null
  crashGuard?: GuardOffer | null
}

/** process-log emits batches. source remains stdout, stderr or launcher. */
export interface DiagnosticLogLine extends LogLine {
  category: 'launcher' | 'game' | 'shaders'
  level: 'info' | 'warn' | 'error'
}

export function buildDiagnostics(config: Config, linesPerSource = 40): Promise<string> {
  return invoke<string>('build_diagnostics', { config, linesPerSource })
}

/** Call from Copy diagnostics or Copy report. Surface clipboard failures to the user. */
export async function copyDiagnostics(config: Config, linesPerSource = 40): Promise<void> {
  await navigator.clipboard.writeText(await buildDiagnostics(config, linesPerSource))
}

export function reportIssue(): Promise<void> {
  return invoke<void>('open_link', { name: 'report-issue' })
}
