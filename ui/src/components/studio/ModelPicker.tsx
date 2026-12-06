import { RefreshCw } from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'

import { SimpleSelect } from '@/components/SimpleSelect'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { api, errorMessage } from '@/lib/api'
import { modelLabel } from '@/lib/providers'
import type { LlmProvider } from '@/lib/types'

/**
 * Sélecteur de modèle : interroge le fournisseur (ce qui valide aussi la connexion).
 * Si l'accès échoue, on retombe sur une saisie libre avec l'erreur affichée.
 */
export function ModelPicker({ provider, value, onChange }: { provider: LlmProvider; value: string; onChange: (m: string) => void }) {
  const [models, setModels] = useState<string[] | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [loading, setLoading] = useState(false)

  const load = useCallback(async () => {
    setLoading(true)
    setError(null)
    try {
      setModels(await api.llmModels(provider))
    } catch (e) {
      setModels(null)
      setError(errorMessage(e))
    } finally {
      setLoading(false)
    }
  }, [provider])

  useEffect(() => {
    void load()
  }, [load])

  const options = models ? (models.includes(value) || !value ? models : [value, ...models]) : []

  return (
    <div className="grid gap-1">
      <div className="flex gap-2">
        {models && models.length > 0 ? (
          <SimpleSelect value={value || null} onChange={onChange} placeholder="Choisir un modèle" options={options.map((m) => ({ value: m, label: modelLabel(m) }))} />
        ) : (
          <Input value={value} onChange={(e) => onChange(e.target.value)} placeholder="Nom du modèle" />
        )}
        <Button type="button" size="icon" variant="outline" title="Recharger la liste des modèles" disabled={loading} onClick={() => void load()}>
          <RefreshCw className={loading ? 'animate-spin' : ''} />
        </Button>
      </div>
      {error && (
        <p className="text-xs text-destructive">
          Liste indisponible : {error}. Vérifiez la connexion dans Paramètres.
        </p>
      )}
      {models && models.length === 0 && <p className="text-xs text-muted-foreground">Aucun modèle renvoyé par ce fournisseur : saisie libre.</p>}
    </div>
  )
}
