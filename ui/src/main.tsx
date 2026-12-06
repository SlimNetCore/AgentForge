import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'

import './index.css'
import App from './App.tsx'
import { JoinScreen } from './components/team/JoinScreen'
import { useSession } from './stores/session'

/** En équipe, rien ne s'affiche avant la connexion ; en local, l'application directement. */
function Root() {
  const team = useSession((s) => s.serverUrl !== null)
  const user = useSession((s) => s.user)
  return team && !user ? <JoinScreen /> : <App />
}

async function bootstrap() {
  // Hors Tauri (navigateur ordinaire en développement) : backend simulé.
  const team = useSession.getState().serverUrl !== null
  if (team) await useSession.getState().restore()
  else if (import.meta.env.DEV && !('__TAURI_INTERNALS__' in window)) {
    const { installMock } = await import('./lib/mock')
    installMock()
  }
  const root = document.getElementById('root')
  if (!root) throw new Error('#root introuvable')
  createRoot(root).render(
    <StrictMode>
      <Root />
    </StrictMode>,
  )
}

void bootstrap()
