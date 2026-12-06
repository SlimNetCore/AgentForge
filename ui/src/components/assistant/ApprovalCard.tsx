import { Check, ShieldQuestion, X } from 'lucide-react'
import { useState } from 'react'

import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import type { HumanRequest } from '@/lib/types'

import { answerFor } from './approvals'

/** L'Assistant veut modifier quelque chose : on voit quoi (avec ses arguments), on autorise ou on refuse. */
export function ApprovalCard({ request, onAnswer, onAllowAll }: { request: HumanRequest; onAnswer: (answer: string) => void; onAllowAll: () => void }) {
  const [refusing, setRefusing] = useState(false)
  const [reason, setReason] = useState('')
  return (
    <div className="grid gap-2 rounded-md border border-state-waiting/50 bg-state-waiting/10 p-2 text-xs" data-testid="approval-card">
      <div className="flex items-center gap-1.5 font-medium">
        <ShieldQuestion className="size-3.5 text-state-waiting" /> {request.title}
      </div>
      <pre className="max-h-40 overflow-auto rounded bg-background/60 p-1.5 whitespace-pre-wrap break-words">{request.detail}</pre>
      {refusing ? (
        <div className="flex gap-2">
          <Input autoFocus value={reason} placeholder="Pourquoi ? (facultatif, l’Assistant le lira)" onChange={(e) => setReason(e.target.value)} onKeyDown={(e) => e.key === 'Enter' && onAnswer(answerFor(false, reason))} />
          <Button size="xs" variant="destructive" onClick={() => onAnswer(answerFor(false, reason))}>
            Refuser
          </Button>
          <Button size="xs" variant="ghost" onClick={() => setRefusing(false)}>
            Retour
          </Button>
        </div>
      ) : (
        <div className="flex flex-wrap gap-2">
          <Button size="xs" onClick={() => onAnswer(answerFor(true, ''))}>
            <Check className="size-3" /> Autoriser
          </Button>
          <Button size="xs" variant="outline" onClick={() => setRefusing(true)}>
            <X className="size-3" /> Refuser
          </Button>
          <Button size="xs" variant="ghost" title="Passe la conversation en « Accepter les modifications » : plus de question" onClick={onAllowAll}>
            Autoriser tout dans cette conversation
          </Button>
        </div>
      )}
    </div>
  )
}
