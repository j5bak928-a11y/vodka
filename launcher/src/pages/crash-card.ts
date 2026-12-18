import type { Crash, GuardChange, GuardOffer, GuardSince } from '../api/diagnostics'
import { icons, launchFields } from '../controls'
import { setNotice } from '../feedback'
import { getLanguage, t } from '../i18n'
import { profileLabel } from '../profile-label'
import { el, tx } from '../render'
import { state } from '../state'
import { esc } from '../ui'
import { views } from '../views'

export function renderCrashCard(crash: Crash): string {
  const code = crash.exitCode == null ? '' : '0x' + crash.exitCode.toString(16).toUpperCase().padStart(8, '0')
  const details = [code, crash.faultingModule].filter(Boolean).join(' · ')
  const title = crash.confidence === 'unknown'
    ? tx('Possible cause · {0}', t(crash.likelyCause))
    : tx(crash.likelyCause)
  return `
    <div class="crash-head">
      <h2 id="crash-title" dir="auto">${title}</h2>
      <button type="button" class="notice-close" id="dismiss-crash" aria-label="${tx('Dismiss')}">${icons.close}</button>
    </div>
    <ol>${crash.nextSteps.map(step => `<li><bdi>${tx(step)}</bdi></li>`).join('')}</ol>
    <div class="console-actions">
      <button type="button" class="btn sm primary" data-action="copy-diagnostics">${icons.copy}<span>${tx('Copy report')}</span></button>
      <button type="button" class="btn sm" data-action="report-issue">${tx('Report issue')}</button>
      <button type="button" class="btn sm" id="view-crash-log" data-tab="Logs">${icons.console}<span>${tx('View log')}</span></button>
      ${details ? `<code dir="ltr">${esc(details)}</code>` : ''}
    </div>
    <section class="crash-guard" id="crash-guard" aria-live="polite" hidden></section>`
}

// The crash guard's offer (crash_guard.rs). It never changes settings by
// itself: every change below starts from a button the player pressed.
type GuardView =
  | { step: 'offer'; offer: GuardOffer }
  | { step: 'turnedOn' }
  | { step: 'restored'; name: string; previous: string }
  | { step: 'back'; name: string }
let guardView: GuardView | undefined
let guardBusy = false

const MAX_CHANGES = 6

function guardDate(seconds: number): string {
  const date = new Date(seconds * 1000)
  try {
    return date.toLocaleString(getLanguage(), { dateStyle: 'medium', timeStyle: 'short' })
  } catch {
    return date.toLocaleString()
  }
}

/** A profile name of at most 40 characters, such as "Last working 18 Dec". */
export function restoredProfileName(seconds: number): string {
  let day: string
  try {
    day = new Date(seconds * 1000).toLocaleDateString(getLanguage(), { day: 'numeric', month: 'short' })
  } catch {
    day = new Date(seconds * 1000).toISOString().slice(0, 10)
  }
  return [...t('Last working {0}', day).replace(/[\u2066-\u2069]/g, '')].slice(0, 40).join('').trim()
}

function guardSettingName(key: string): string {
  const label = state.definitions.get(key)?.label ?? launchFields.find(field => field.key === key)?.label
  return label ? t(label) : key
}

function guardValue(value: string): string {
  if (value === '') return t('Default')
  if (value === 'true') return t('On')
  if (value === 'false') return t('Off')
  return value
}

function renderChanges(changes: GuardChange[]): string {
  // From the value that crashed to the one that worked. Arrows are not mirrored
  // in right-to-left text, so Arabic uses ← as its translated breadcrumbs do.
  const arrow = getLanguage() === 'ar' ? '←' : '→'
  const shown = changes.slice(0, MAX_CHANGES).map(change =>
    `<li><bdi>${esc(guardSettingName(change.key))}</bdi>: <bdi>${esc(guardValue(change.crashed))}</bdi> ${arrow} <bdi>${esc(guardValue(change.worked))}</bdi></li>`)
  if (changes.length > MAX_CHANGES) shown.push(`<li>${tx('And {0} more', changes.length - MAX_CHANGES)}</li>`)
  return `<p>${tx('Changes back to what worked:')}</p><ul>${shown.join('')}</ul>`
}

function renderSince(since: GuardSince): string {
  const notes: string[] = []
  if (since.version) notes.push(tx('VODKA was updated from {0} to {1}.', since.version[0], since.version[1]))
  if (since.modsAdded.length) notes.push(tx('Mods enabled since then: {0}', since.modsAdded.join(', ')))
  if (since.modsRemoved.length) notes.push(tx('Mods disabled since then: {0}', since.modsRemoved.join(', ')))
  return notes.length ? `<p class="crash-guard-note">${notes.join(' ')}</p>` : ''
}

export function renderGuard(view: GuardView): string {
  const busy = guardBusy ? ' disabled' : ''
  const later = `<button type="button" class="btn sm ghost" data-action="crash-guard-later"${busy}>${tx('Not now')}</button>`
  if (view.step === 'turnedOn') {
    return `<p>${tx('Crash guard is on. It will remember your settings the next time a session works.')}</p>`
  }
  if (view.step === 'restored') {
    return `<p>${tx('Switched to the profile “{0}”. Your previous profile “{1}” is unchanged.', profileLabel(view.name), profileLabel(view.previous))}</p>
      <div class="console-actions">
        <button type="button" class="btn sm" data-action="crash-guard-back"${busy}>${tx('Switch back')}</button>
      </div>`
  }
  if (view.step === 'back') {
    return `<p>${tx('Switched back to the profile “{0}”.', profileLabel(view.name))}</p>`
  }
  const { offer } = view
  const heading = `<h3>${tx('Crashes in a row: {0}', offer.crashes)}</h3>`
  switch (offer.kind) {
    case 'turnOn':
      return `${heading}
        <p>${tx('Turn on the crash guard to remember the settings of your next session that works. If the game crashes again later, VODKA can offer to go back to them.')}</p>
        <div class="console-actions">
          <button type="button" class="btn sm primary" data-action="crash-guard-on"${busy}>${tx('Turn on crash guard')}</button>
          ${later}
        </div>`
    case 'nothingSaved':
      return `${heading}<p>${tx('No session has worked since the crash guard was turned on, so there are no settings to go back to yet.')}</p>`
    case 'unchanged':
      return `${heading}
        <p>${tx('Your settings are the same as on {0}, when they worked, so switching back would not change anything.', guardDate(offer.since.started))}</p>
        ${renderSince(offer.since)}`
    case 'restore':
      return `${heading}
        <p>${tx('These settings worked on {0}.', guardDate(offer.since.started))}</p>
        ${renderChanges(offer.changes)}
        ${renderSince(offer.since)}
        <p class="crash-guard-note">${tx('Switching adds them as a new profile. Your current profile stays as it is.')}</p>
        <div class="console-actions">
          <button type="button" class="btn sm primary" data-action="crash-guard-restore"${busy}>${tx('Switch to those settings')}</button>
          ${later}
        </div>`
  }
}

function drawGuard(): void {
  const host = el('crash-guard')
  if (!host) return
  host.hidden = !guardView
  if (guardView) host.innerHTML = renderGuard(guardView)
  else host.replaceChildren()
}

// The shell passes the profile and Settings handlers in, so this page does
// not import the Settings page (and its styles) into the crash card.
type GuardActions = {
  turnOn(): Promise<boolean>
  editProfile(operation: { kind: 'restore' | 'select'; name: string }): Promise<boolean>
}

export async function runCrashGuardAction(name: string, actions: GuardActions): Promise<void> {
  if (name === 'crash-guard-later') {
    guardView = undefined
    drawGuard()
    el('dismiss-crash')?.focus({ preventScroll: true })
    return
  }
  const view = guardView
  if (!view || guardBusy || state.updateInstalling) return
  let run: (() => Promise<GuardView | undefined>) | undefined
  if (name === 'crash-guard-on' && view.step === 'offer' && view.offer.kind === 'turnOn') {
    run = async () => await actions.turnOn() ? { step: 'turnedOn' } : undefined
  } else if (name === 'crash-guard-restore' && view.step === 'offer' && view.offer.kind === 'restore') {
    const previous = state.config.activeProfile
    const restored = restoredProfileName(view.offer.since.started)
    run = async () => await actions.editProfile({ kind: 'restore', name: restored })
      ? { step: 'restored', name: state.config.activeProfile, previous }
      : undefined
  } else if (name === 'crash-guard-back' && view.step === 'restored') {
    run = async () => await actions.editProfile({ kind: 'select', name: view.previous })
      ? { step: 'back', name: view.previous }
      : undefined
  }
  if (!run) return
  guardBusy = true
  drawGuard()
  try {
    const next = await run()
    // A new run or dismissal replaced the view meanwhile: keep that one.
    if (next && guardView === view) guardView = next
  } finally {
    guardBusy = false
    drawGuard()
    // The pressed button was replaced; keep keyboard focus in the card.
    const target = el('crash-guard')?.querySelector<HTMLButtonElement>('button:not([disabled])') ?? el('dismiss-crash')
    target?.focus({ preventScroll: true })
  }
}

// IDs describe the diagnosis and can recur on a later run. An active status
// clears the previous diagnosis, including a notice the player dismissed.
let announcedCrash: string | undefined
let crashNotice: typeof state.notice

export function updateCrashCard(): void {
  const host = el('crash-card')
  const crash = state.process?.crash
  if (crashNotice && (host || !crash)) {
    if (state.notice === crashNotice) setNotice()
    crashNotice = undefined
  }
  if (!crash) announcedCrash = undefined
  if (!host) {
    if (crash && announcedCrash !== crash.id) {
      announcedCrash = crash.id
      setNotice('The game closed unexpectedly', true, [
        { label: 'View crash details', action: 'view-crash', primary: true },
      ])
      crashNotice = state.notice
      el('notice')?.scrollIntoView({ block: 'nearest' })
    }
    return
  }
  if (!crash) {
    if (host.hidden) return
    host.hidden = true
    host.replaceChildren()
    return
  }
  // Chrome also refreshes on unrelated settings and hardware changes.
  // Keep focus and selection in the card until the next run or dismissal.
  if (!host.hidden && announcedCrash === crash.id) return
  announcedCrash = crash.id
  host.innerHTML = renderCrashCard(crash)
  host.hidden = false
  const offer = state.process?.crashGuard
  guardView = offer ? { step: 'offer', offer } : undefined
  drawGuard()
  el('dismiss-crash')!.onclick = () => {
    if (state.updateInstalling || !state.process) return
    state.process.crash = null
    views.updateChrome()
    el('topbar-launch')?.focus({ preventScroll: true })
  }
  // The delegated data-tab handler navigates after this local click handler.
  el('view-crash-log')!.onclick = () => {
    if (state.updateInstalling) return
    state.logFilter = 'problems'
    state.logSearch = ''
    state.autoScroll = true
  }
  host.scrollIntoView({ block: 'nearest' })
}
