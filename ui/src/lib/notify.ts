const KEY = 'agentforge.notifications'

export const notificationsEnabled = () => localStorage.getItem(KEY) !== 'off'
export const setNotificationsEnabled = (on: boolean) => localStorage.setItem(KEY, on ? 'on' : 'off')

const inTauri = () => typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window

/**
 * Notification système (fin d'exécution, validation requise). Envoyée seulement si la fenêtre
 * n'a pas le focus : inutile de notifier quelqu'un qui regarde déjà l'application.
 */
export async function notify(title: string, body: string, force = false): Promise<boolean> {
  if (!inTauri() || !notificationsEnabled() || (!force && document.hasFocus())) return false
  try {
    const { isPermissionGranted, requestPermission, sendNotification } = await import('@tauri-apps/plugin-notification')
    if (!(await isPermissionGranted()) && (await requestPermission()) !== 'granted') return false
    sendNotification({ title, body })
    return true
  } catch {
    return false
  }
}
