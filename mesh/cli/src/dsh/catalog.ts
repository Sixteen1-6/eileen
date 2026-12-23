/** Read only the registry built into this release, even on a forced refresh. */
import { env } from '../config/env.js'
import { ENGINES } from '../engines/types.js'
import { bundledDshRegistry, DshRegistryEntrySchema, HARNESS_MONOREPO, type DshRegistryEntry } from './registry.js'

export interface StoreCatalog { spec: 1; entries: DshRegistryEntry[] }

/** Ignore future optional fields/engines, but never cache a damaged or ambiguous catalog. */
export function parseStoreCatalog(value: unknown): StoreCatalog {
  if (!value || typeof value !== 'object') throw new Error('Invalid Store catalog')
  const catalog = value as Record<string, unknown>
  if (catalog.spec !== 1 || !Array.isArray(catalog.entries) || catalog.entries.length > 25_000) throw new Error('Unsupported Store catalog')
  const entries: DshRegistryEntry[] = []
  const seen = new Set<string>()
  for (const raw of catalog.entries) {
    if (!raw || typeof raw !== 'object') throw new Error('Invalid catalog entry')
    const item = raw as Record<string, unknown>
    if (item.kind !== undefined && item.kind !== 'agent' && item.kind !== 'viewer') continue
    if (item.kind !== 'viewer' && typeof item.engine === 'string' && !(ENGINES as readonly string[]).includes(item.engine)) continue
    const parsed = DshRegistryEntrySchema.strip().parse(item)
    const url = new URL(parsed.repo)
    if (url.protocol !== 'https:' || url.username || url.password || /[\x00-\x20\x7f]/.test(parsed.repo)) throw new Error('Catalog sources must be public HTTPS repositories')
    if (seen.has(parsed.id)) throw new Error(`Duplicate catalog id: ${parsed.id}`)
    seen.add(parsed.id)
    // A community entry cannot grant itself first-party installation trust.
    const firstParty = parsed.repo.replace(/\.git$/, '') === HARNESS_MONOREPO
      && parsed.id.startsWith('autonomous/')
      && parsed.path === `store/${parsed.kind === 'viewer' ? 'viewers' : 'agents'}/${parsed.id.slice('autonomous/'.length)}`
    entries.push({ ...parsed, verified: firstParty && parsed.verified === true })
  }
  return { spec: 1, entries: entries.sort((a, b) => a.id.localeCompare(b.id)) }
}

function withStoreRef(entries: DshRegistryEntry[]): DshRegistryEntry[] {
  const ref = env.HARNESS_STORE_REF
  return ref ? entries.map(entry => entry.path && entry.repo.replace(/\.git$/, '') === HARNESS_MONOREPO ? { ...entry, ref } : entry) : entries
}

export function currentDshRegistry(): DshRegistryEntry[] { return withStoreRef(bundledDshRegistry()) }
export async function refreshDshRegistry(_force = false): Promise<DshRegistryEntry[]> { return currentDshRegistry() }
export function catalogEntry(id: string): DshRegistryEntry | undefined { return currentDshRegistry().find(entry => entry.id === id) }
