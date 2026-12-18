import { t } from './i18n'

/** The name shown for a profile: built-in names follow the UI language. */
function profileLabel(name: string): string {
  if (name === 'Default') return t('Default')
  const automatic = /^Profile ([1-9]\d*)$/.exec(name)
  return automatic ? t('Profile {0}', automatic[1]) : name
}

export { profileLabel }
