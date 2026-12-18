import assert from 'node:assert/strict'
import { registerHooks } from 'node:module'
import test from 'node:test'

// Resolve Vite's extensionless imports for the actual crash card.
const vite = {
  resolve(specifier, context, next) {
    const local = specifier.startsWith('.') && context.parentURL?.includes('/launcher/src/')
    return next(local && !specifier.endsWith('.ts') ? specifier + '.ts' : specifier, context)
  },
}
const hooks = registerHooks(vite)
const { setLanguage } = await import('../src/i18n.ts')
const { state } = await import('../src/state.ts')
const { connectViews } = await import('../src/views.ts')
const { renderGuard, restoredProfileName, runCrashGuardAction, updateCrashCard } = await import('../src/pages/crash-card.ts')
hooks.deregister()

const crash = { id: 'gpu-hang', exitCode: 1, faultingModule: null, confidence: 'likely', likelyCause: 'GPU hang', nextSteps: [] }
const since = { started: 1_766_000_000, version: ['1.4.0', '1.5.0'], modsAdded: ['<b>New</b>'], modsRemoved: [] }
const changes = [
  { key: 'console', worked: 'series-s', crashed: 'series-x' },
  { key: 'mipBias', worked: '', crashed: '-1' },
  { key: 'asyncCompute', worked: 'false', crashed: 'true' },
]
const buttons = html => [...html.matchAll(/data-action="(crash-guard-[a-z]+)"/g)].map(match => match[1])

test('each offer says what happened and offers only the matching choice', () => {
  state.definitions = new Map([['mipBias', { label: 'Texture <sharpness>' }]])
  const turnOn = renderGuard({ step: 'offer', offer: { kind: 'turnOn', crashes: 2 } })
  assert.match(turnOn, /Crashes in a row: 2/)
  assert.deepEqual(buttons(turnOn), ['crash-guard-on', 'crash-guard-later'])
  const nothing = renderGuard({ step: 'offer', offer: { kind: 'nothingSaved', crashes: 3 } })
  assert.match(nothing, /No session has worked/)
  assert.deepEqual(buttons(nothing), [])
  const unchanged = renderGuard({ step: 'offer', offer: { kind: 'unchanged', crashes: 2, since } })
  assert.match(unchanged, /would not change anything/)
  assert.match(unchanged, /updated from 1\.4\.0 to 1\.5\.0/)
  assert.deepEqual(buttons(unchanged), [])

  const restore = renderGuard({ step: 'offer', offer: { kind: 'restore', crashes: 2, since, changes } })
  assert.deepEqual(buttons(restore), ['crash-guard-restore', 'crash-guard-later'])
  assert.match(restore, /Console profile<\/bdi>: <bdi>series-x<\/bdi> → <bdi>series-s</)
  assert.match(restore, /Texture &lt;sharpness&gt;<\/bdi>: <bdi>-1<\/bdi> → <bdi>Default</)
  assert.match(restore, /Async Compute[^<]*<\/bdi>: <bdi>On<\/bdi> → <bdi>Off</)
  assert.match(restore, /Mods enabled since then: &lt;b&gt;New&lt;\/b&gt;/)
  assert.doesNotMatch(restore, /<b>|Mods disabled/)
  assert.doesNotMatch(restore, /And \d+ more/)

  const many = Array.from({ length: 9 }, (_, index) => ({ key: 'k' + index, worked: '1', crashed: '2' }))
  const long = renderGuard({ step: 'offer', offer: { kind: 'restore', crashes: 2, since: { ...since, version: null, modsAdded: [] }, changes: many } })
  assert.equal(long.match(/<li><bdi>/g).length, 6)
  assert.match(long, /And 3 more/)
  assert.doesNotMatch(long, /crash-guard-note">(?!Switching)/)
})

test('in Arabic each change points from the value that crashed to the one that worked', async () => {
  // Catalogs load lazily, through the same extensionless imports.
  const catalogs = registerHooks(vite)
  globalThis.document = { documentElement: {} }
  try {
    await setLanguage('ar', null)
    const html = renderGuard({ step: 'offer', offer: { kind: 'restore', crashes: 2, since, changes } })
    assert.match(html, /<bdi>series-x<\/bdi> ← <bdi>series-s<\/bdi>/)
    assert.doesNotMatch(html, /→/)
  } finally {
    await setLanguage('en', null)
    catalogs.deregister()
  }
})

test('a restored profile gets a short readable name', () => {
  const name = restoredProfileName(since.started)
  assert.match(name, /^Last working \S/)
  assert.ok([...name].length <= 40)
  assert.doesNotMatch(name, /[\u2066-\u2069]/)
})

function card(offer) {
  const host = { hidden: true, replaceChildren() { this.innerHTML = '' }, scrollIntoView() {} }
  const guard = { hidden: true, innerHTML: '', replaceChildren() { this.innerHTML = '' }, querySelector: () => null }
  const focused = []
  const dismiss = { focus() { focused.push('dismiss') } }
  const elements = { 'crash-card': host, 'crash-guard': guard, 'dismiss-crash': dismiss, 'view-crash-log': {} }
  globalThis.document = { getElementById: id => elements[id] }
  connectViews({ updateChrome() {} })
  state.updateInstalling = false
  state.config = { activeProfile: 'Profile 2', profiles: {} }
  state.process = { kind: 'play', active: false, failed: true, crash: { ...crash, id: 'crash-' + Math.random() }, crashGuard: offer }
  updateCrashCard()
  return { guard, focused }
}

test('restoring and switching back only happen when pressed and report what changed', async () => {
  const { guard, focused } = card({ kind: 'restore', crashes: 2, since, changes })
  assert.equal(guard.hidden, false)
  assert.match(guard.innerHTML, /Switch to those settings/)

  const edits = []
  const actions = {
    turnOn: async () => assert.fail('the restore offer cannot turn the guard on'),
    async editProfile(operation) {
      edits.push(operation)
      state.config.activeProfile = operation.kind === 'restore' ? operation.name : operation.name
      return true
    },
  }
  await runCrashGuardAction('crash-guard-on', actions)
  assert.deepEqual(edits, [])
  await runCrashGuardAction('crash-guard-restore', actions)
  assert.equal(edits.length, 1)
  assert.equal(edits[0].kind, 'restore')
  assert.match(edits[0].name, /^Last working /)
  assert.match(guard.innerHTML, /Your previous profile “Profile 2” is unchanged/)
  assert.deepEqual(buttons(guard.innerHTML), ['crash-guard-back'])
  assert.deepEqual(focused, ['dismiss'])

  await runCrashGuardAction('crash-guard-back', actions)
  assert.deepEqual(edits[1], { kind: 'select', name: 'Profile 2' })
  assert.match(guard.innerHTML, /Switched back to the profile “Profile 2”/)
  assert.deepEqual(buttons(guard.innerHTML), [])
})

test('a failed save keeps the offer, double clicks run once and Not now hides it', async () => {
  const { guard } = card({ kind: 'restore', crashes: 2, since, changes })
  const pending = []
  const actions = {
    turnOn: async () => false,
    editProfile: () => new Promise(resolve => pending.push(resolve)),
  }
  const first = runCrashGuardAction('crash-guard-restore', actions)
  assert.match(guard.innerHTML, /data-action="crash-guard-restore" disabled/)
  const second = runCrashGuardAction('crash-guard-restore', actions)
  assert.equal(pending.length, 1)
  for (const resolve of pending) resolve(false)
  await Promise.all([first, second])
  assert.match(guard.innerHTML, /data-action="crash-guard-restore">/)

  await runCrashGuardAction('crash-guard-later', actions)
  assert.equal(guard.hidden, true)
  assert.equal(guard.innerHTML, '')
})

test('the turn-on offer only reports success once the setting was saved', async () => {
  const { guard } = card({ kind: 'turnOn', crashes: 2 })
  let saved = false
  const actions = { turnOn: async () => saved, editProfile: async () => assert.fail('no profile change') }
  await runCrashGuardAction('crash-guard-on', actions)
  assert.deepEqual(buttons(guard.innerHTML), ['crash-guard-on', 'crash-guard-later'])
  saved = true
  await runCrashGuardAction('crash-guard-on', actions)
  assert.match(guard.innerHTML, /Crash guard is on/)

  const none = card(null)
  assert.equal(none.guard.hidden, true)
})
