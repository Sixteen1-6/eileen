export interface RouterAgent {
  id: string
  name: string
  engine?: string
  gateway?: 'ori' | null
  recentSummary?: string
  prompts?: string[]
  machine?: string

}

export interface RouteDecision {
  agentId: string
  confidence: number
  reason: string
  needNewAgent: boolean
  via?: string
  scores?: Array<{ agentId: string; confidence: number }>
}

const ROUTE_STOP_WORDS = new Set([
  // Vietnamese function words
  'la', 'co', 'cua', 'cho', 'den', 'tu', 'mot', 'nao', 'vao', 'nay', 'do', 'khi', 'thi', 'ma', 'ra',
  'len', 'xuong', 'nhung', 'hay', 'hoac', 'duoc', 'bi', 'se', 'da', 'dang', 'roi', 'chua', 'khong',
  'gi', 'sao', 'tai', 've', 'voi', 'boi', 'neu', 'vi', 'nen', 'cung', 'van', 'chi', 'moi', 'rat',
  'qua', 'cai', 'nhu', 'the', 'thu', 'con', 'de', 'trong', 'ngoai', 'tren', 'duoi', 'hon', 'nua',
  // English function words
  'and', 'or', 'of', 'to', 'in', 'on', 'at', 'for', 'with', 'is', 'are', 'was', 'were', 'be', 'it',
  'this', 'that', 'what', 'how', 'when', 'why', 'who', 'an', 'as', 'by', 'from', 'me', 'my', 'you',
  'your', 'we', 'us', 'do', 'does', 'did', 'can', 'will', 'would', 'should', 'about',
])

function routeTokens(s: string): string[] {
  const norm = s.normalize('NFD').replace(/[\u0300-\u036f]/g, '').replace(/[\u0111\u0110]/g, 'd').toLowerCase()
  return norm.split(/[^a-z0-9]+/).filter((t) => t.length >= 2 && !ROUTE_STOP_WORDS.has(t))
}

// Score names and recent activity locally.
export function pickAgentHeuristic(
  transcript: string,
  agents: RouterAgent[],
  continuity?: RouterContinuity,
): RouteDecision {
  const words = new Set(routeTokens(transcript))
  // Only while the conversation is plausibly still going. An id that is no longer on the list scores
  // nothing by construction — nobody is matched against it.
  const stillTalking = continuity && continuity.agoMs <= CONTINUITY_WINDOW_MS ? continuity.agentId : ''
  const ranked = agents
    .map((agent) => {
      const nameHits = routeTokens(agent.name).filter((t) => words.has(t)).length
      const recentHits = routeTokens(agent.recentSummary ?? '').filter((t) => words.has(t)).length
      const carried = agent.id === stillTalking ? CONTINUITY_SCORE : 0
      return { agent, score: nameHits * 3 + recentHits + carried }
    })
    // STABLE on a tie, and that matters more than it looks: with no match at all every score is 0, and
    // the winner has to stay "the first agent" — the same answer this function has always given — rather
    // than whatever a sort happened to bubble up.
    .sort((a, b) => b.score - a.score)
  const best = ranked[0]
  const matched = (best?.score ?? 0) > 0
  const winner = matched ? 0.4 : 0.2
  return {
    agentId: best?.agent.id ?? agents[0]?.id ?? '',
    // UNCHANGED, and deliberately so: the dial and the backend gate auto-dispatch on this number, and
    // the cap at 0.4 is what keeps a router that could not run from ever dispatching on its own.
    confidence: winner,
    reason: matched ? 'heuristic name/recent match' : 'closest agent (router unavailable)',
    needNewAgent: false,
    // Scaled UNDER the winner rather than invented: a name matcher can say "this one beat the others",
    // and that is all these say. They are for a picker to draw a bar with, never for a threshold.
    scores: ranked.slice(1, ROUTE_SCORED_ROWS).map((entry) => ({
      agentId: entry.agent.id,
      confidence: best && best.score > 0
        ? Math.max(0.05, Math.min(winner - 0.05, (entry.score / best.score) * winner))
        : 0.1,
    })),
  }
}

export const ROUTE_SCORED_ROWS = 5

/**
 * Who this person was last talking to, for a router deciding where a follow-up belongs.
 *
 * The single strongest signal there is for a second question, and the one nothing else could supply:
 * "Chiến tranh thế giới thứ nhất kết thúc vào năm nào?" names no agent, matches no name, and belongs
 * beyond reasonable doubt to whichever agent just answered the same question about the second world war
 * nineteen seconds earlier.
 */
export interface RouterContinuity {
  agentId: string
  agoMs: number
}

/**
 * How recently counts as "still the same conversation".
 *
 * Five minutes. Long enough to cover thinking, reading the answer and asking the next thing; short
 * enough that the agent you used before lunch does not quietly win an unrelated afternoon question.
 */
export const CONTINUITY_WINDOW_MS = 5 * 60_000

/** What continuity is worth to the fallback matcher: one name hit. Enough to break a tie and to beat
 *  incidental word overlap, not enough to outrank an agent the words actually describe. */
const CONTINUITY_SCORE = 3

export const ROUTE_CLASSIFY_MS = 12_000

export async function routeVoiceTask(
  transcript: string,
  agents: RouterAgent[],
  _signal?: AbortSignal,
  _timeoutMs: number = ROUTE_CLASSIFY_MS,
  continuity?: RouterContinuity,
): Promise<RouteDecision> {
  // A SHELL IS NEVER A DESTINATION. Every caller builds its candidates from the same agent list, and
  // that list carries terminals now — they are tiles the dial can reach. But routing delivers by
  // typing the words in and pressing Enter, and in a shell that is not a prompt to be edited, it is a
  // command that has already run. Dropped here, at the one point all three callers pass through, so
  // no future caller has to remember. The tile's own Voice button is hidden for the same reason.
  agents = agents.filter((agent) => agent.engine !== 'terminal')
  if (agents.length === 0) {
    return { via: 'empty-machine', agentId: '', confidence: 0, reason: 'no agents in machine', needNewAgent: true }
  }
  if (agents.length === 1) {
    return { via: 'only-agent', agentId: agents[0].id, confidence: 1, reason: 'only agent in machine', needNewAgent: false }
  }
  return { ...pickAgentHeuristic(transcript, agents, continuity), via: 'heuristic' }
}
