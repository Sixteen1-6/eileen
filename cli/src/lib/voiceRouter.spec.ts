import { describe, it, expect } from 'vitest'
import { pickAgentHeuristic, routeVoiceTask, type RouterAgent } from './voiceRouter.js'

describe('the second world war, then the first', () => {
  // The exact sequence from the desk, 2026-09-09: WW2 was routed to the history agent, and 19 seconds
  // later "…thứ nhất…" was routed to an agent about the World Cup with 0.4 confidence. Three separate
  // defects lined up, and each one is pinned below.
  const HISTORY = '562d0376'
  const WORLDCUP = '58998f92'
  const WW1 = 'Chiến tranh thế giới thứ nhất kết thúc vào năm nào?'

  /** As the agents looked at that moment: names are previous questions, recaps are bare answers. */
  const DESK: RouterAgent[] = [
    { id: WORLDCUP, name: 'Worldcup dc to chuc may lan roi', recentSummary: 'World Cup được tổ chức mấy lần rồi', engine: 'claude' },
    { id: HISTORY, name: 'Thomas Edison vs Nikola Tesla', recentSummary: 'Chiến tranh thế giới thứ hai kết thúc vào năm nào?', engine: 'claude' },
    { id: 'dbae0db4', name: 'Ai sang tác bài thơ Bình ngô đại cáo', recentSummary: 'ai sáng tác bài thơ đó', engine: 'claude' },
  ]

  it('follows the conversation when the recap is only the answer', () => {
    // What the router used to see for the history agent was the RECAP of that turn — the model answered
    // "1945.", so that is what the recap said, and it shares nothing with the next question.
    const answersOnly = DESK.map((agent) =>
      agent.id === HISTORY ? { ...agent, recentSummary: '1945.' } : agent)
    expect(pickAgentHeuristic(WW1, answersOnly).agentId).not.toBe(HISTORY)   // the bug, preserved

    // With the QUESTION on record instead, the same matcher lands on the history agent.
    expect(pickAgentHeuristic(WW1, DESK).agentId).toBe(HISTORY)
  })

  it('does not let function words decide it', () => {
    // "thế giới" and "năm" appear in both the question and the World Cup agent's history. They are the
    // most common words in the sentence and they carried the whole ranking.
    const stripped = DESK.map((agent) =>
      agent.id === HISTORY ? { ...agent, recentSummary: '1945.' } : agent)
    const decision = pickAgentHeuristic(WW1, stripped)
    // Nothing genuinely matches now, so it must not claim a match — 0.2 is "closest agent", not a hit.
    expect(decision.confidence).toBe(0.2)
    expect(decision.reason).toContain('closest agent')
  })

  it('carries a follow-up back to the agent just spoken to, even with nothing else to go on', () => {
    // A follow-up that shares no content words at all with anything on the desk.
    const bare = 'còn cái thứ nhất thì sao'
    expect(pickAgentHeuristic(bare, DESK, { agentId: HISTORY, agoMs: 19_000 }).agentId).toBe(HISTORY)
    // …and lets go once the conversation has plainly ended.
    const stale = pickAgentHeuristic(bare, DESK, { agentId: HISTORY, agoMs: 45 * 60_000 })
    expect(stale.agentId).not.toBe(HISTORY)
  })

  it('does not let continuity beat an agent the words actually name', () => {
    const named = pickAgentHeuristic('worldcup tổ chức mấy lần', DESK, { agentId: HISTORY, agoMs: 5_000 })
    expect(named.agentId).toBe(WORLDCUP)
  })

})

it('only matches local names and never selects a terminal', async () => {
  const terminal = { id: 'sh', name: 'build', engine: 'terminal' }
  expect(await routeVoiceTask('build', [terminal])).toMatchObject({ needNewAgent: true })
  const agent = { id: 'a', name: 'build', engine: 'claude' }
  expect(await routeVoiceTask('build', [terminal, agent])).toMatchObject({ agentId: 'a', confidence: 1 })
  expect(await routeVoiceTask('build', [agent, { id: 'b', name: 'test' }]))
    .toMatchObject({ agentId: 'a', via: 'heuristic', confidence: 0.4 })
})
