# OSINT tools and data sources for Eileen's self-audit mode

Research date: 2026-12-13. Scope: research only. No repository was modified, and no personal name or email was put in any web request.

## How to read this report

Every claim carries a source tag. Tags are listed in full in the Sources section at the end.

- `[R-x]` means I read it in a repository cloned today into a local folder (shallow clones, HEAD commit and date given in Sources).
- `[W-x]` means a web page fetched today. Most fetches returned a stored copy that was summarised by a fetch tool, so treat exact numbers as "as reported on that page on the retrieval date".
- `[BK]` means my background knowledge, not checked in this session. Treat these as leads to confirm.
- `[PROPOSAL]` marks my own design recommendation, not a fact about an existing tool.

Section 8 lists what I could not verify.

## 1. Summary

1. **The best free username data is no longer where most guides say it is.** WhatsMyName was archived on 2026-11-09 and its dataset is frozen at 691 sites `[R-wmn]`. Maigret is now the most active and largest manifest: 18,117 site entries, a database stamped today, an MIT licence, and a built-in confidence function `[R-maigret]`. Sherlock is smaller (481 sites) but has the best automated false-positive control: a daily CI job that publishes an exclusion list `[R-sherlock]`.
2. **Email-registration probes are the weakest link.** holehe's last commit is 2024-09-10 and socialscan's is 2024-01-20 `[R-holehe]` `[R-socialscan]`. For a self-audit there is a better source that no outside investigator has: the person's own inbox, password manager and "sign in with" lists `[PROPOSAL]`.
3. **Breach data has a clear free tier and a clear paid tier.** HIBP's breach catalogue and Pwned Passwords are free and need no key. Per-email search needs a paid key (from $4.39 a month). The privacy-preserving k-anonymity email search needs Pro ($379 a month) `[W-hibp-api]` `[W-hibp-sub]`.
4. **California's DROP is live and processing.** Consumers could file from 2026-01-01, and brokers had to start processing on 2026-08-01, re-checking at least every 45 days `[W-drop-how]` `[W-drop-proc]`. It has no public API that I found, so Eileen should walk a California resident to it, not automate it.
5. **Open opt-out automation exists and is uneven.** Projects range from 5 brokers verified end to end (optout, AGPL) to "750+" by bulk email (eraser, MIT) `[W-optout]` `[W-eraser]`. The verified-per-broker model is the one to copy.
6. **Accuracy comes from three things the best tools already do:** two-sided markers (a "found" string and a "not found" string), treating a blocked request as "unknown" and never as "absent", and extracting profile fields to cross-check identity `[R-maigret]` `[R-wmn]` `[R-sherlock]`.

## 2. Username and email footprint tools

### 2.1 Comparison

| Tool | Licence | HEAD commit (date) | Size | How the manifest stays fresh | False-positive handling |
|---|---|---|---|---|---|
| Sherlock | MIT | 8d04b63 (2026-12-02) | 481 sites | Fetches live manifest from `data.sherlockproject.xyz` at run time; CI validates changed targets | Daily CI job builds an exclusions list; WAF fingerprints give a separate WAF status |
| Maigret | MIT | 14062a4 (2026-12-13) | 18,117 entries, 1,015 disabled | `db_meta.json` with SHA-256 and minimum version; client checks every 24 hours | high / medium / low confidence; error detection; self-check and FP-probe utilities |
| WhatsMyName | CC BY-SA 4.0 | abcb19d (2026-11-09) | 691 sites | **Archived. No further updates** | Two-sided checks (code and string for both outcomes); `known` accounts; `protection` tags |
| Blackbird | CC BY-NC-SA 4.0 (see note) | 471ef97 (2026-11-03) | WMN list plus 16 email sites | Hash-compares local list to WMN `main` and re-downloads | Inherits WMN; metadata extraction; AI summary |
| holehe | GPL-3.0 | 14da70f (2024-09-10) | about 123 module files | Hand-written Python module per site | Per-result `rateLimit` flag; `frequent_rate_limit` per module |
| socialscan | MPL-2.0 | 5ae42d0 (2024-01-20) | 8 platforms seen in the enum I read | Hand-written class per platform | Queries registration endpoints; claims "100% accuracy" |
| GHunt | AGPL-3.0 | 5ee8939 (2026-04-10) | Google only | Code tracks Google's internal endpoints | Needs the operator's own Google session |
| user-scanner | MIT | not cloned | "2510+" username, "210+" email (README) | Python module per site | Not described on the page |

Sources for the table: `[R-sherlock]` `[R-maigret]` `[R-wmn]` `[R-blackbird]` `[R-holehe]` `[R-socialscan]` `[R-ghunt]` `[W-userscanner]`.

### 2.2 Sherlock

- **Manifest.** `sherlock_project/resources/data.json` holds 481 sites. Detection types are `status_code` (327), `message` (127) and `response_url` (27) `[R-sherlock]`. So two thirds of Sherlock's checks rest on the HTTP status alone, which is the weakest evidence type.
- **Freshness.** By default the client does not use its bundled file. `sites.py` sets `MANIFEST_URL = "https://data.sherlockproject.xyz"`, and a code comment says this is to stop users reporting false positives that are already fixed `[R-sherlock]`.
- **False positives.** The workflow `.github/workflows/exclusions.yml` runs every day at 05:00. It runs the `validate_targets_fp` tests, collects every site whose false-positive test came back "Claimed", and pushes `false_positive_exclusions.txt` to an `exclusions` branch. The client downloads that list and drops those sites unless `--ignore-exclusions` is passed `[R-sherlock]`.
- **WAF handling.** `sherlock.py` keeps a list of WAF fingerprints (for example an AWS CloudFront marker dated 2024-11-11) and returns `QueryStatus.WAF` when one matches, so a block is not reported as found or as not found `[R-sherlock]`.
- **Maintenance.** Active: last commit 11 days ago; four CI workflows (exclusions, regression, site list, validate modified targets) `[R-sherlock]`.
- **Limit.** Sherlock does not read the profile page for identity fields, so it cannot tell whether a found account is the same person `[R-sherlock]`.

### 2.3 Maigret

- **Manifest.** `maigret/resources/data.json` has 18,117 site entries, 36 engine templates and a tag list. 13,140 entries are engine-based: Discourse (2,170 plus 1,252 JSON), XenForo (1,508), phpBB search (1,365), Gitea (741), uCoz (709), Flarum (606) `[R-maigret]`. That is the reason the count is so high: one tested template covers thousands of forum installs. A third-party guide still says "3,000+" `[W-maxintel]`, which does not match the file I read today.
- **Freshness.** `db_meta.json` carries `updated_at` (2026-12-13T12:32:15Z), `sites_count`, `min_maigret_version` (0.5.0), `data_sha256` and `data_url`. `db_updater.py` checks the meta file at most every 24 hours, downloads the database if compatible, and caches it in `~/.maigret/` `[R-maigret]`. This is a clean pattern to copy: a tiny signed-style meta file, a hash, and a minimum client version.
- **Confidence.** `checking.py` has `get_confidence()` `[R-maigret]`:
  - **high**: profile data was extracted from the page, or the page passed both a presence marker and an absence marker in a 2xx response.
  - **medium**: a presence marker only, or no marker but the response names the user.
  - **low**: a status code, a redirect, or a missing "not found" text alone; a similar-name search; or an error status.
- **Blocked is not absent.** `error_detection.py` classifies 403, 401, 429, 999 and 5xx as check errors. Its docstring states the rule plainly: "A refused request is never evidence that the username is free" `[R-maigret]`.
- **Identity extraction.** Maigret uses the `socid_extractor` library to pull IDs, names and linked usernames out of profile pages, and can recurse on newly found usernames `[R-maigret]`.
- **Manifest health tooling.** `utils/fp_probe_top_sites.py` scans several unrelated known-claimed usernames and reports any site that says "claimed" for all of them, since that site's check is probably broken. `utils/selfcheck_triage.py` ranks false negatives and errors from `--self-check --diagnose` `[R-maigret]`. Each site entry also stores `usernameClaimed` and `usernameUnclaimed` test values `[R-maigret]`.
- **AI summary.** `ai.py` sends the report to an OpenAI-compatible API. Its prompt contains a rule worth copying: one username is often used by several different people, so cluster accounts by consistent name, links, bio and location before summarising, and never merge attributes across clusters `[R-maigret]`.
- **Maintenance.** Very active (commit today, version 0.6.7) `[R-maigret]`.

### 2.4 WhatsMyName

- **Status.** The README states: "As of November 9, 2026, WhatsMyName is no longer maintained. This repository is archived and read-only." The final dataset has 691 sites and stays at its current URL `[R-wmn]`. The maintainer warns the data "will get less accurate over time. Treat results as leads to verify, not as facts" `[R-wmn]`.
- **Why it still matters.** The schema is the cleanest in the field. Each site has `e_code` and `e_string` (exists) and `m_code` and `m_string` (missing). The README's algorithm says found requires both the exists code and string, not found requires both the missing code and string, and anything else is unknown `[R-wmn]`. It also carries `known` accounts for regression tests, a `valid: false` flag (1 entry), and `protection` tags (33 Cloudflare, 6 CloudFront, 3 DDoS-Guard, 1 captcha, and others) `[R-wmn]`.
- **Licence.** CC BY-SA 4.0, stated in the data file itself `[R-wmn]`.
- **Consequence.** Any tool that only wraps WMN is now on a frozen list. Blackbird is the main example (see below).

### 2.5 Blackbird

- **Design.** Username search downloads `wmn-data.json` from WhatsMyName `main`, hashes it, and re-downloads on change `[R-blackbird]`. Email search uses its own `data/email-data.json` with 16 sites. That file extends the WMN schema with `input_operation` (for example `hash-sha256` for Gravatar) and a `metadata` list of JSON paths to extract name, avatar, location and linked accounts `[R-blackbird]`. The declarative metadata paths are a good idea to borrow.
- **Licence.** `blackbird/.github/LICENSE` is CC BY-NC-SA 4.0. There is no root LICENSE file, and `docs/LICENSE` differs from it; I did not read the second file `[R-blackbird]`. Treat Blackbird's own data as non-commercial until confirmed.
- **Risk.** Its username coverage now depends on an archived upstream `[R-wmn]` `[R-blackbird]`.

### 2.6 holehe and socialscan (email registration probes)

- **holehe** has one hand-written async function per site. The Snapchat module I read fetches a page for an XSRF token, then posts to a login endpoint and reads a `hasSnapchat` field. Each result has `exists`, `rateLimit`, and optional `emailrecovery` and `phoneNumber` (partially masked recovery details) `[R-holehe]`. The README says it "does not alert the target email" and lists some modules as using "password recovery" `[R-holehe]`. Because the checks are code against private endpoints, they rot quickly, and the last commit is 2024-09-10 `[R-holehe]`. I did not test which modules still work.
- **socialscan** queries registration endpoints and claims "100% accuracy" `[R-socialscan]`. It is small and has been untouched since 2024-01-20 `[R-socialscan]`.
- **user-scanner** is the 2026 successor in this niche: MIT, 5.5k stars on the upstream page, a module per site under `email_scan/` and `user_scan/`, and an MCP server `[W-userscanner]`. The page I fetched did not explain how email checks work, whether the address owner is notified, or how false positives are handled. Its site counts on the page are inconsistent (2,710+ versus 2,720+) `[W-userscanner]`.

### 2.7 GHunt

GHunt looks up a Google account by email or Gaia ID and has `email`, `gaia`, `drive`, `geolocate` and `spiderdal` modules `[R-ghunt]`. It needs the operator to log in with their own Google cookies through a browser extension `[R-ghunt]`. It is AGPL-3.0 `[R-ghunt]`. For a self-audit, most of what GHunt reveals is visible to the user directly in their own Google Account pages, without relying on internal endpoints `[BK]`.

### 2.8 Other 2026 entries

- **OpenOSINT** (agentic, covered in 3.6).
- **osint-d2**, **NExfil**, **Social Analyzer**, **Snoop** are named in a November 2026 guide, with only qualitative accuracy claims `[W-maxintel]`. I did not inspect them.

## 3. Frameworks: module architecture and evidence model

### 3.1 SpiderFoot

- **Architecture.** Publisher and subscriber. Each module declares `watchedEvents()` and `producedEvents()` and emits events with `notifyListeners()` `[R-spiderfoot]`. The `modules/` directory holds 234 files `[R-spiderfoot]`.
- **Evidence model.** `SpiderFootEvent` has `confidence`, `visibility` and `risk` (0 to 100; defaults 100, 100, 0), a `sourceEvent` link, and a SHA-256 `hash`, so every item traces back to the root input `[R-spiderfoot]`. The database has a `false_positive` column and queries can filter on it and on the parent's flag `[R-spiderfoot]`. In practice most modules leave confidence at the default `[BK]`.
- **Maintenance.** Upstream's last commit is 2023-11-05 `[R-spiderfoot]`. A community fork, spiderfoot-ng 4.4.10 (MIT, released 2026-06-03), updates dependencies and the UI `[W-sfng]`.

### 3.2 recon-ng

- **Architecture.** A console framework with installable modules and a per-workspace SQLite database `[R-reconng]`.
- **Evidence model.** Typed tables: `domains`, `companies`, `hosts`, `contacts`, `credentials`, `leaks`, `profiles`, `repositories`, and others. Every table has a `module` column recording which module wrote the row, plus `notes` `[R-reconng]`. There is no confidence field `[R-reconng]`.
- **Licence and activity.** GPL-3.0; last commit 2026-10-05 `[R-reconng]`.

### 3.3 theHarvester

- **Architecture.** One file per source under `theHarvester/discovery/` (about 75), including `bravesearch`, `duckduckgosearch`, `mojeek`, `githubcode`, `haveibeenpwned`, `hibpverified`, `crtsh`, and `rdap`-style WHOIS providers `[R-harvester]`.
- **Source tiers.** The README now classifies sources as P0 (queries an existing provider or dataset without touching the target), P1 (DNS) and P2 (direct), and notes that "passive" still means the provider receives the target string `[R-harvester]`. It also says a source "can complete with zero findings, stop early with partial evidence, or fail without erasing evidence retained by other sources" `[R-harvester]`. Both ideas fit Eileen.
- **Licence and activity.** GPL-2.0; commit yesterday `[R-harvester]`.

### 3.4 Maltego Graph CE

Closed source. Free with a Maltego ID; up to 10,000 entities per graph, 24 results per transform, and at least 200 data credits a month `[W-maltego]`. Its model is entities and transforms on a graph `[BK]`. It is not something Eileen can embed.

### 3.5 IntelOwl

- **Architecture.** A Django application with separate plugin managers for analyzers, connectors, pivots, playbooks, visualizers, ingestors and investigations `[R-intelowl]`. There are about 120 observable analyzers, including `haveibeenpwned`, `hibp_breaches`, `hibp_passwords`, `rdap`, `emailrep`, `hudsonrock` and `phoneinfoga_scan` `[R-intelowl]`.
- **Evidence model.** A data model layer normalises analyzer output with an `evaluation` field and a `reliability` score from 0 to 10 (default 5) `[R-intelowl]`.
- **Licence and activity.** AGPL-3.0; last commit 2026-09-02 `[R-intelowl]`. It is built for threat intelligence on indicators, not for personal footprints.

### 3.6 Agentic OSINT in 2026

- **OpenOSINT** (MIT, version 2.38.2 released 2026-11-15) wraps 21 tools behind a natural-language agent and an MCP server. It shells out to Sherlock, holehe, sublist3r and phoneinfoga, and calls HIBP, RDAP, WHOIS, GitHub and paste search `[W-openosint]`.
- **Evidence model.** Every finding cites the tool call that produced it. Entities are stored in a FollowTheMoney graph with statement-level provenance, and `same_as` merge candidates go to a human review queue `[W-openosint]`.
- **Safety default.** Passive by default; tools that touch the target are hidden from the MCP tool list until `--allow-active` is set. The page warns "Passive is not private" `[W-openosint]`.
- **Maigret** and **user-scanner** both ship AI or MCP features of their own `[R-maigret]` `[W-userscanner]`.

### 3.7 What to take from the frameworks

| Idea | Seen in | Why Eileen wants it |
|---|---|---|
| Every finding links to the event or tool call that produced it | SpiderFoot, OpenOSINT, recon-ng | The user can ask "why do you think this is mine?" and get an answer |
| A merge of two identities is a reviewed step, never automatic | OpenOSINT, Maigret's AI prompt | Prevents mixing a stranger's accounts into the user's report |
| Source tiers by how much they reveal and to whom | theHarvester, OpenOSINT | Lets Eileen say what leaves the device before it leaves |
| Partial failure keeps the other evidence | theHarvester | One blocked source does not sink the audit |
| A false-positive flag stored on the finding | SpiderFoot | The user's "not mine" answer is remembered on re-scan |

## 4. Self-audit sources

### 4.1 Breach exposure: Have I Been Pwned

**Free, no key** `[W-hibp-api]`:
- The breach catalogue (`/breaches`, `/breach/{name}`, `/latestBreach`, `/dataClasses`).
- Pwned Passwords range search: send the first 5 characters of the SHA-1 hash, match the rest locally. No rate limit and no attribution requirement.

**Needs a paid key** `[W-hibp-api]` `[W-hibp-sub]`:
- `/breachedAccount/{email}` and `/pasteAccount/{email}`: Core, Pro or High RPM. Core 1 is $4.39 a month (billed yearly) at 10 requests a minute.
- `/breachedAccount/range/{6-char SHA-1 prefix}` (k-anonymity email search): Pro or High RPM only, added 2026-03-30 `[W-hibp-kanon]`. Pro 1 is $379 a month. Non-matching results "must be immediately discarded".
- Stealer logs by email: Pro or higher, and the address must be on a domain the caller has verified.
- Domain search: the domain must be verified (DNS TXT record, meta tag, file, or an email to one of five role aliases: admin, hostmaster, info, security, webmaster). Verification by API needs Pro.

**Terms that matter** `[W-hibp-api]`:
- Authenticated calls must send a user agent.
- Breach and paste data is CC BY 4.0: show a clear, visible attribution with a link to HIBP.
- Prohibited: use intended to harm breach victims, circumventing limits, misrepresenting the user agent, and automating undocumented endpoints.
- Per-email search excludes sensitive and retired breaches. Sensitive breaches are returned by the verified-domain search.
- Test addresses on `hibp-integration-tests.com` work with an all-zero key, which lets Eileen's tests run without real addresses.

**Self-check flow.** HIBP's free tier includes browser search and email notifications `[W-hibp-sub]`. Subscribing to notifications verifies the address by email, and the verified owner can then see sensitive breaches `[BK]`. This matches Eileen's own "prove one identifier" step.

**Options for Eileen** `[PROPOSAL]`:
1. Always run Pwned Passwords locally for any password the user chooses to test. It is free and the password never leaves the device.
2. For email, the cheapest correct path is a Core key held by the user or by Eileen's connector, called only for addresses the user has proven.
3. If Eileen ever operates a shared key at scale, the k-anonymity endpoint means the server never sees which address was checked. The cost is Pro.
4. If the user owns a domain, walk them through domain verification, which shows every address on it, including sensitive breaches.

### 4.2 Data brokers and people-search sites

**What the open projects do:**

| Project | Licence | Method | Coverage | Human steps |
|---|---|---|---|---|
| optout (Blake104/OptOut) 0.2.0, 2026-05-13 | AGPL-3.0 | Playwright; one YAML file per broker with steps (`navigate`, `form_fill`, `click`, `wait_for`, `prompt_user_if_present`, `capture`); deadlines in SQLite; re-scan and re-queue | 5 brokers, all verified end to end on 2026-05-10 | Pauses for CAPTCHA "by design"; human confirms email |
| auto-identity-remove | MIT | Playwright plus some email opt-outs; `brokers.js` with selectors; pulls California and Vermont registries; monthly job; skips brokers with a success in the last 90 days | 44 hand-mapped plus about 490 through a generic runner; none of the 44 marked verified | CAPTCHA through a paid solver, or flagged manual; confirmation emails tracked, retried after 14 days |
| eraser (digisamroc/eraser and forks) | MIT | Sends templated GDPR or CCPA emails by SMTP; `brokers.yaml` with id, email, opt-out URL, region, category | "750+" | Confirmation links and forms tracked as pending tasks |
| symeraseme (formerly openeraseme) | MIT | Not described on the page | Unknown | PyPI shows a "change of provenance" warning |
| Big-Ass-Data-Broker-Opt-Out-List | CC BY-NC-SA | A curated manual guide, updated 2026-09-27 | About 45 people-search sites, with priority marks | Marks which need an ID, a phone call or payment |

Sources: `[W-optout]` `[W-air]` `[W-eraser]` `[W-symerase]` `[W-badbool]`.

**Lessons:**
- **Parent-company clusters cut the work.** One Intelius opt-out covers about 17 sites; BeenVerified covers PeopleLooker and PeopleSmart; Whitepages covers 411.com `[W-badbool]`.
- **Bulk email has a low yield.** In a UC Irvine study (June 2025), of 454 registered California brokers sent CCPA requests, 52% answered within 45 days, 5% answered late and 43% never answered; dozens asked for more personal data to verify identity `[W-proton]`.
- **Registries are incomplete.** A Privacy Rights Clearinghouse study (April 2025) counted 750 broker groups, with 291 missing from California's registry `[W-proton]`.
- **Opt-out pages are sometimes hidden.** The Markup (August 2025) found 35 of 499 registered California brokers had `noindex` on their opt-out pages `[W-proton]`. A maintained list of opt-out URLs is therefore worth more than a search.
- **Sending more data to remove data is a real cost.** Some opt-outs need a face image and ID (PimEyes) or a phone call (Whitepages) `[W-badbool]`. Eileen should say so before the user starts.

### 4.3 Search engine results

- theHarvester's source list shows which search back ends are still scriptable in late 2026: Brave, DuckDuckGo, Mojeek, Baidu, Yahoo, and paid SERP providers `[R-harvester]`.
- Microsoft retired the Bing Search APIs in August 2025, and Google has restricted its Custom Search JSON API for new customers `[BK]`. Confirm both before choosing a provider.
- OpenOSINT generates search-operator queries ("dorks") and can run them live `[W-openosint]`. For a self-audit the useful set is small: exact full name with city, each email address in quotes, each phone number in common formats, each username in quotes, and the home address in quotes `[PROPOSAL]`.

### 4.4 Google "Results about you"

- On 2026-02-10 Google added government ID numbers (driver's licence, passport, Social Security number) to the tool, which already monitored contact details such as phone number and home address `[W-google-ray]`.
- Setup is in the Google app (account photo, then "Results about you") or at `goo.gle/resultsaboutyou`. Google then monitors and notifies the user when matching results appear `[W-google-ray]`.
- The February 2026 change rolled out in the United States first `[W-google-ray]`.
- Removing a result from Search does not remove it from the web `[W-google-ray]`.
- I found no API. Eileen should deep-link the user, then record that monitoring is on `[PROPOSAL]`.
- The same announcement covered easier removal of non-consensual explicit images, according to several news headlines `[W-search-ray]`. I could not fetch the detail.

### 4.5 Reverse image search for your own photos

I ran one search on this and did not fetch the result pages, so this subsection is mostly unverified.

- General reverse image search (Google Lens, Bing Visual Search, Yandex, TinEye) finds copies of a specific picture. TinEye offers a paid API; Google Lens has no official public API `[BK]`.
- Face search engines (PimEyes, FaceCheck) find other pictures of the same face. PimEyes' opt-out requires a face image and a photo ID with sensitive data blurred; FaceCheck's removal takes an optional ID or selfie `[W-badbool]`.
- Recommendation `[PROPOSAL]`: start with exact-copy search of the user's own profile pictures (the avatars Eileen already found on confirmed accounts). Offer face search as an explicit extra step with a clear warning that it uploads a face to a third party. Do perceptual-hash comparison of avatars locally, as a cross-check signal for section 5.

### 4.6 Code and paste leaks

- GitHub secret scanning runs automatically and free on public repositories. Push protection blocks only a subset of patterns, skips public pushes over 50 MB, and does not block a push with more than 1,000 existing secrets `[W-gh-scope]`. GitHub reported 39 million leaked secrets in 2024 `[W-search-gh]` (headline only; not fetched).
- For a self-audit, three checks give the most value `[PROPOSAL]`:
  1. Scan the user's own public repositories and gists, including full git history, with an open scanner. gitleaks is MIT and TruffleHog is AGPL-3.0 `[BK]`; both run locally.
  2. List the email addresses in the user's public commits. Commit metadata often exposes a personal address `[BK]`. Suggest GitHub's no-reply address setting.
  3. Query HIBP's paste endpoint for each proven email (paid key) `[W-hibp-api]`.
- theHarvester has `githubcode`, `gitlabsearch` and `sourcegraph` sources, and OpenOSINT has `search_github` and `search_paste`, as reference implementations `[R-harvester]` `[W-openosint]`.

### 4.7 Domains and WHOIS

- RDAP is the structured successor to WHOIS, and both IntelOwl and OpenOSINT ship RDAP lookups `[R-intelowl]` `[W-openosint]`.
- For each domain the user owns, check whether the registrant name, address, phone and email are public or redacted `[PROPOSAL]`.
- Historical WHOIS archives are held by commercial providers (theHarvester lists `whoisxml` and `whoisfreaks`) `[R-harvester]`. Turning on privacy today does not remove old records `[BK]`; say this plainly.
- Certificate transparency (`crtsh`, `certspotter` in theHarvester) reveals subdomains, which can expose a home server `[R-harvester]`.

### 4.8 Sources only the owner can use

This is where a self-audit can beat any outside OSINT tool `[PROPOSAL]`:

- **The inbox.** Search the user's own mail connector for sign-up, welcome and "verify your email" messages. Each one is proof of an account, with no probing of third-party sites and no false positives from name collisions.
- **Password manager or browser saved logins.** An export lists accounts by site and username.
- **"Sign in with" lists.** Google, Apple, Facebook and GitHub each show the third-party apps connected to the account.
- **Data export and access requests.** GDPR Article 15 and CCPA access rights let the user ask a broker what it holds before asking for deletion `[BK]`.

Username enumeration then becomes the tool for finding what the user has forgotten, and the inbox becomes the ground truth for calibrating it.

## 5. Accuracy: reducing false positives and presenting "possibly yours"

### 5.1 What the tools do today

| Technique | Where | Source |
|---|---|---|
| Two-sided match: need the "found" code and string; need the "missing" code and string; else unknown | WhatsMyName | `[R-wmn]` |
| Three-level confidence from the type of evidence | Maigret `get_confidence()` | `[R-maigret]` |
| Blocked, rate-limited or errored means "could not check" | Maigret `error_detection.py`; Sherlock `QueryStatus.WAF` | `[R-maigret]` `[R-sherlock]` |
| Known-claimed and known-unclaimed test accounts per site | Maigret, WhatsMyName, Sherlock tests | `[R-maigret]` `[R-wmn]` `[R-sherlock]` |
| Daily CI that disables sites which claim a random username exists | Sherlock exclusions | `[R-sherlock]` |
| Probe with unrelated real usernames; a site that claims all is broken | Maigret `fp_probe_top_sites.py` | `[R-maigret]` |
| Extract profile fields and cluster by consistency before attributing | Maigret (`socid_extractor`, AI prompt) | `[R-maigret]` |
| Human review queue for identity merges | OpenOSINT | `[W-openosint]` |
| Per-finding provenance and a stored false-positive flag | SpiderFoot | `[R-spiderfoot]` |
| Anti-bot tags per site | WhatsMyName `protection`; Maigret (405 entries tagged) | `[R-wmn]` `[R-maigret]` |

Two different questions are being answered, and tools often blur them:

1. **Existence:** does an account with this handle exist on this site?
2. **Ownership:** is it this person's account?

A common username can score high on the first and near zero on the second. A third-party guide makes the same point: no enumerator eliminates false positives on common usernames `[W-maxintel]`.

### 5.2 A scoring model for Eileen `[PROPOSAL]`

Keep two scores per finding and show a label derived from both.

**Existence score (did the check work?)**

| Evidence | Level |
|---|---|
| Found marker and not-found marker both configured, found marker present, 2xx | strong |
| Found marker only, or page names the handle | medium |
| Status code or redirect only | weak |
| WAF, 403, 429, 5xx, timeout | unknown (never "absent") |

On top of that, run a control probe on any site that returns "found" with weak evidence: request a random 16-character handle on the same site. If that also returns "found", discard the finding and mark the site as broken for this session. This is Sherlock's and Maigret's CI idea applied at run time.

**Ownership score (is it yours?)**

Add points for each independent signal that links the account to a proven identifier:

| Signal | Weight |
|---|---|
| Account appears in the user's own inbox, password manager or "sign in with" list | decisive |
| Profile shows a proven email, phone or the bio code | decisive |
| Profile links to another account that is already confirmed, or is linked from one | strong |
| Avatar perceptual hash matches a confirmed account's avatar | strong |
| Display name matches and location matches | medium |
| Display name matches only | weak |
| Handle matches only | weak; weaker still if the handle is short or a dictionary word |

Subtract for contradictions: a different name, a different country, an account created before the user says they first used the handle, or a language the user does not use.

**Handle rarity.** Estimate how common the handle is from its length, whether it is a dictionary word or a common first name, and how many sites return a hit with conflicting profile data. A rare handle raises the prior; a common one lowers it.

**Labels shown to the user**

| Label | Rule | What Eileen does |
|---|---|---|
| Yours | A decisive signal | Lists it; offers clean-up actions |
| Probably yours | Strong existence, and two or more independent ownership signals with no contradiction | Lists it; asks for a quick yes or no |
| Possibly yours | Existence medium or better, and handle match with at most one weak signal | Shows it in a separate group with the reason; no clean-up action until confirmed |
| Probably not yours | A contradiction | Collapsed by default |
| Could not check | Blocked or errored | Listed with the site name, so the user can check by hand |

**Presentation rules**

- State the reason in one line: "Same avatar as your GitHub and links to your site" is better than "82%".
- Do not show a percentage unless it has been calibrated. Calibrate against the inbox ground truth from 4.8: for users who connect mail, compare predicted labels with accounts proven by sign-up emails.
- Store every "mine" and "not mine" answer on the finding so the next scan does not ask again.
- Cluster first, then label. If hits split into two consistent groups, say "this handle looks like it is used by two people" and ask which is the user.
- Never offer a deletion or opt-out action on a "possibly yours" item. A removal request for a stranger's account or broker record is the main harm a self-audit tool can do.
- For people-search records, ownership needs name plus at least one of: a current or past address, age or birth year, a proven phone or email, or a relative the user confirms.

## 6. Legal and terms landscape

This section is information for design, not legal advice.

### 6.1 California Delete Act and DROP, as of December 2026

- **Timeline.** DROP opened to consumers on 2026-01-01. Brokers had to begin processing on 2026-08-01 `[W-drop-how]` `[W-drop-proc]`.
- **Take-up.** More than 242,000 Californians had filed by 2026-02-27, with about 18,000 in the first 48 hours. Registered brokers rose from 459 in June 2025 to more than 575 in February 2026 `[W-iapp]`. The agency's own page says a single request reaches "over 600" brokers `[W-drop-about]`.
- **Who can use it.** California residents only. Residency is checked through the California Identity Gateway (vendors Socure and Login.gov), which does not create an account or store the information `[W-drop-consumer]` `[W-drop-how]`.
- **What the consumer enters.** Required: name, date of birth, ZIP code. Optional and repeatable: other names, emails, phone numbers, mobile advertising IDs, connected TV IDs, VINs. More identifiers make a match more likely `[W-drop-how]`. The consumer gets an 8-digit DROP ID `[W-drop-how]`.
- **Matching.** Brokers receive six hashed lists: name plus date of birth plus ZIP; email; phone; advertising ID; name plus VIN; connected TV ID `[W-drop-proc]`.
- **Broker duties.** Download lists at least every 45 days; process and report within 45 days of download; keep a suppression list; delete newly collected matching data without a new request `[W-drop-proc]`. From 2027-01-01, processing must be done within 30 days under AB 883 `[W-drop-proc]`.
- **Statuses the consumer sees.** Pending, Deleted, Opted-out (no exact match, so sale and sharing stop), Exempted, Record not found. Status can take up to 90 days to appear `[W-drop-how]`.
- **Not covered.** First-party data given directly to a business, exempt data, and publicly available information `[W-drop-how]` `[W-manatt]`.
- **Penalties.** $200 a day for failing to register and $200 a day per consumer for failing to process, plus costs. Audits start 2028-01-01, then every three years `[W-manatt]`.
- **Authorized agents.** Allowed only with the consumer's authorization and if the agent meets Cal. Code Regs. tit. 11, § 7001(d). The consumer's residency must be verified first, and the agent must disclose name, email and business name `[W-drop-consumer]`.
- **Brokers may not contact the consumer to verify a DROP request** `[W-manatt]`.

**For Eileen** `[PROPOSAL]`: do not act as an authorized agent in version one. Tell a California user that DROP exists, open it, help them gather every identifier Eileen has confirmed (each email, phone and past name), and store the DROP ID reference and a reminder to check status after 90 days. Then use Eileen's own scan as an independent check: a people-search record still visible after a "Deleted" status is worth reporting to the agency.

### 6.2 Other United States law

- Seven states have standalone data broker laws: Vermont, California, Nevada, Texas, Oregon, Connecticut and New Jersey. All but Nevada require registration `[W-fpf]`.
- Connecticut SB 4 (signed 2026-05-27) requires broker registration from 2027-01-01 and a state deletion mechanism by 2028-07-01, with broker compliance by 2028-10-01 `[W-fpf]`.
- There is no federal broker registry law, and the CFPB withdrew its proposed FCRA rule for brokers in May 2025 `[W-fpf]`.
- Under the CCPA a business has 45 days to respond to a deletion request `[W-optout]` `[W-proton]`. Consumers may use an authorized agent, and a business may ask for proof of authorization `[BK]`.

### 6.3 GDPR and UK GDPR

- Article 15 (access) and Article 17 (erasure) apply to any controller holding the person's data. The controller must respond within one month, extendable in some cases, and may ask for information needed to confirm identity `[BK]`. The optout project encodes a 30-day window for Article 17 `[W-optout]`.
- A self-audit by the data subject on their own data is the lowest-risk OSINT case. Risk returns when the scan sweeps in other people (relatives on a people-search record, or a stranger with the same handle). Keep those out of storage or discard them at once, in the same spirit as HIBP's rule to discard non-matching k-anonymity results `[W-hibp-api]` `[PROPOSAL]`.

### 6.4 Terms of service and automation

- **Enumeration tools probe sites in ways their terms may forbid.** Username checks fetch public profile URLs. Email checks call sign-up, login or recovery endpoints `[R-holehe]` `[R-socialscan]`. Certifying "this is me" does not change a site's terms, but it removes the main ethical objection, which is profiling someone else.
- **HIBP** forbids automating undocumented endpoints `[W-hibp-api]`, so Eileen must use the documented API and not script the website.
- **Opt-out automation.** Filling a broker's own opt-out form for yourself is the use the form exists for. The open projects differ on CAPTCHAs: optout stops and asks the human "by design"; auto-identity-remove can pay a solving service `[W-optout]` `[W-air]`. Stopping for the human is the safer default and matches Eileen's voice-first, user-present model `[PROPOSAL]`.
- **Self-hosted versus agent.** optout argues that because the user runs it for themselves, authorized-agent rules do not apply `[W-optout]`. That is the project's own view, not a ruling. If Eileen's servers submit requests for users, the agent rules are in play; if the user's own device submits them, the position is stronger `[PROPOSAL]`.
- **Licence terms on data** are covered in 7.2.

## 7. Recommendations for Eileen

### 7.1 Source order

Run in this order. Each tier is more thorough, and each reveals a little more to third parties.

| Tier | Source | Cost | What leaves the device |
|---|---|---|---|
| 0 | Proof step: bio code or emailed link | Free | Nothing new |
| 1 | Owner-only sources: inbox search, password manager export, "sign in with" lists (4.8) | Free | Nothing (uses the user's own connectors) |
| 1 | Pwned Passwords k-anonymity check | Free | 5 hash characters |
| 2 | HIBP breach and paste search for each proven email | From $4.39 a month | The email address, to HIBP |
| 2 | Username scan with the merged manifest, top sites first, then the full set | Free | The handle, to each site |
| 2 | Profile extraction and clustering on hits | Free | Page fetches |
| 3 | Search engine queries for name, email, phone, address | Free to low | The query, to the search provider |
| 3 | People-search check against a curated broker list | Free | Name and city, to each broker's search |
| 3 | Own public code: secret scan and commit-email list | Free | Nothing (local scan of public repositories) |
| 3 | Domains: RDAP and certificate transparency | Free | The domain name |
| 4 | Email-registration probes (holehe or user-scanner style) | Free | The email, to each site's sign-up or recovery endpoint |
| 4 | Face search | Varies | A face image, to a third party |

Tier 4 is offered, not skipped: it is last because it is the least reliable and reveals the most, and tier 1 usually answers the same question better.

Clean-up actions, in order of payoff:
1. Change breached passwords and turn on two-factor sign-in for accounts in breaches.
2. Revoke leaked secrets; rewrite or delete exposed repositories.
3. Turn on Google "Results about you" monitoring.
4. California residents: file DROP with every confirmed identifier.
5. People-search opt-outs, parent companies first.
6. Delete or lock forgotten accounts, using each site's own deletion page.
7. Turn on WHOIS privacy.
8. GDPR or CCPA letters for anything left.

### 7.2 Manifests and licences

Eileen is MIT. The table says what can be reused and how.

| Asset | Licence | Recommendation |
|---|---|---|
| Sherlock `data.json` and its exclusions list | MIT | Reuse. Keep the copyright notice. Also consume the daily exclusions list as a freshness signal |
| Maigret `data.json`, engines, `db_meta.json` pattern | MIT | Primary manifest. Reuse with notice. Copy the meta, hash and minimum-version update pattern |
| Maigret confidence and error rules | MIT | Re-implement in Rust; credit the source |
| WhatsMyName `wmn-data.json` | CC BY-SA 4.0 | Use as a separate, attributed data file loaded at run time. Do not merge it into an MIT manifest, because adapted data must stay share-alike. Weight it down over time since it is frozen |
| Blackbird `email-data.json` | CC BY-NC-SA 4.0 (one of two licence files) | Do not ship. Borrow only the idea of declarative metadata paths |
| holehe modules | GPL-3.0 | Do not copy code. If used, run it as a separate program the user installs |
| socialscan | MPL-2.0 | File-level copyleft; avoid copying, low value now |
| GHunt | AGPL-3.0 | Do not embed |
| user-scanner | MIT | Candidate for email-probe modules; inspect the code first |
| recon-ng, theHarvester | GPL-3.0, GPL-2.0 | Ideas only |
| IntelOwl | AGPL-3.0 | Ideas only |
| OpenOSINT | MIT | Study its provenance graph and MCP tool design |
| auto-identity-remove, eraser | MIT | Broker lists and templates can seed Eileen's broker file; verify each entry |
| optout | AGPL-3.0 | Copy the idea of a declarative step format; write Eileen's own schema |
| Big-Ass-Data-Broker-Opt-Out-List | CC BY-NC-SA | Link to it. Do not embed if Eileen is ever used commercially |
| HIBP breach data | CC BY 4.0 | Use; show visible attribution and a link |
| California and Vermont broker registries | Public records | Use as the base broker list |

Whether running a GPL or AGPL command-line tool as a separate process affects Eileen's own licence is a legal question I did not research; get a view before shipping any such integration.

**One manifest format** `[PROPOSAL]`. Define Eileen's own site schema as a superset:

- From WhatsMyName: found code and string, missing code and string, POST body, headers, characters to strip, anti-bot tags.
- From Maigret: engine templates, a separate probe URL and display URL, a username regex, claimed and unclaimed test handles, tags and rank.
- From Blackbird: declarative paths for profile fields.
- New: a last-verified date and a rolling health score per site.

Write importers for the three upstream formats. Because the checker is then pure data plus an HTTP client, it runs in the Rust core on desktop and on a phone, with no Python.

### 7.3 Staying accurate and fresh `[PROPOSAL]`

1. **Nightly canary.** For every site, check the claimed test handle (expect found) and a random handle (expect not found). Publish a signed health file. Clients skip sites that failed, as Sherlock's exclusions do.
2. **Run-time control probe** on weak-evidence hits (5.2).
3. **Upstream sync.** Pull Maigret's meta file daily, and Sherlock's manifest and exclusions daily. Treat WhatsMyName as static.
4. **Engine detection.** Maigret's engine templates mean a new Discourse or XenForo forum can be added by URL alone. Reuse that.
5. **Anti-bot honesty.** Sites tagged as protected go to "could not check" unless the request succeeds cleanly. Do not use proxy networks or CAPTCHA solvers by default.
6. **Rate and politeness.** One request per site per identifier, with a small concurrency cap per host and an honest user agent where the source requires one (HIBP does).
7. **Broker file with verification dates.** Each broker entry stores its parent company, opt-out URL, method, required proof, and the date a human last confirmed the flow, as optout does. Show unverified entries as guides, not automations.
8. **Re-scan.** Brokers re-list people. Re-check people-search sites on a schedule (auto-identity-remove uses monthly, with a 90-day skip after success) and compare with the last result.
9. **Feedback loop.** Use confirmed "mine" and "not mine" answers, and inbox ground truth, to tune weights. Keep this on the device unless the user opts in.
10. **Evidence store.** Every finding keeps its source, request time, the marker that matched, and a short snippet. Discard page content for accounts labelled "not mine".

### 7.4 The one-minute experience `[PROPOSAL]`

Voice-first, with a simple screen that fills in as results arrive.

| Time | What happens |
|---|---|
| 0 to 10 s | User says "audit me". Eileen states the terms: this is for your own footprint, you certify it is you, and here is what will be sent where. User says yes. Eileen offers the two proofs: put a short code in a profile bio, or click an emailed link |
| 10 to 20 s | Proof confirmed. Eileen starts tier 1 and tier 2 together. First spoken result within seconds: "Your email is in 4 known breaches; one exposed a password" |
| 20 to 45 s | The top few hundred sites finish. Eileen speaks a three-line summary: confirmed accounts, breaches, and broker listings found so far. The full scan continues in the background |
| 45 to 60 s | Eileen asks at most three yes or no questions on the highest-value "possibly yours" items, then proposes the top three clean-up actions and offers to start the first |
| After | The long tail (full manifest, broker checks, code scan) completes in the background. Eileen sends one summary when done and schedules a re-scan |

Screen layout: four counters (Yours, Possibly yours, Could not check, Fixed), a list grouped by risk, and a one-line reason on every item. Each item has at most two buttons: "Mine" or "Not mine" before confirmation, and "Fix" after.

Wording rules: say "possibly yours" and give the reason; never say "we found you on" for an unconfirmed item; say "could not check" when blocked; state what clean-up cannot do (removing a search result does not remove the page; old WHOIS records stay in archives).

## 8. What I could not verify

- **Tool behaviour at run time.** I read source and manifests but ran no scans. I did not measure any tool's false-positive rate, and I found no published measured comparison; the one guide I read gives only qualitative ratings `[W-maxintel]`.
- **holehe and socialscan module health.** Inferred as degraded from the commit dates only.
- **user-scanner internals.** Not cloned. How its email checks work and whether they notify the address owner is unknown.
- **Blackbird's licence.** Two licence files differ; I read only the first lines of one.
- **Star counts and release dates** for most projects. GitHub pages returned blank date fields.
- **DROP after August 2026.** I have rules and early take-up numbers, but no figures on how many deletions brokers have reported since processing began. Two state pages (a July 2026 explainer and an August 2026 governor's release) would not load because of a redirect loop.
- **AB 883's 30-day rule** comes from one agency page summary; I did not read the bill.
- **Google's February 2026 explicit-image changes** and whether "Results about you" is now available outside the United States. The TechCrunch fetch failed.
- **Search APIs.** The status of Bing and Google programmatic search is from memory.
- **Reverse image and face search** pricing, APIs and opt-out flows, apart from the two facts from the opt-out list.
- **gitleaks and TruffleHog licences**, and GitHub's 39 million figure, which I saw only as a headline.
- **GDPR and CCPA specifics** (article numbers and deadlines) are from memory, apart from the 45-day and 30-day windows cited by project pages.
- **Whether running GPL or AGPL tools as separate processes** is compatible with Eileen's distribution model.
- **All web facts** came through a fetch tool that summarises stored copies. Numbers should be re-checked against the live page before they are quoted to users.

## 9. Sources

### Repositories (cloned 2026-12-13, shallow; HEAD commit and commit date)

- `[R-sherlock]` github.com/sherlock-project/sherlock, 8d04b63, 2026-12-02. Files read: `sherlock_project/sites.py`, `sherlock_project/sherlock.py`, `sherlock_project/resources/data.json`, `.github/workflows/exclusions.yml`, `LICENSE`, `pyproject.toml`.
- `[R-maigret]` github.com/soxoj/maigret, 14062a4, 2026-12-13. Files read: `maigret/checking.py` (`get_confidence`), `maigret/error_detection.py`, `maigret/db_updater.py`, `maigret/ai.py`, `maigret/resources/data.json`, `db_meta.json`, `ai_prompt.txt`, `utils/fp_probe_top_sites.py`, `utils/selfcheck_triage.py`, `LICENSE`.
- `[R-wmn]` github.com/WebBreacher/WhatsMyName, abcb19d, 2026-11-09. Files read: `README.md`, `wmn-data.json`, `LICENSE.md`.
- `[R-blackbird]` github.com/p1ngul1n0/blackbird, 471ef97, 2026-11-03. Files read: `README.md`, `src/config.py`, `src/modules/whatsmyname/list_operations.py`, `data/email-data.json`, `.github/LICENSE`.
- `[R-holehe]` github.com/megadose/holehe, 14da70f, 2024-09-10. Files read: `README.md`, `holehe/modules/social_media/snapchat.py`, module tree, `LICENSE.md`.
- `[R-socialscan]` github.com/iojw/socialscan, 5ae42d0, 2024-01-20. Files read: `README.md`, `socialscan/platforms.py` (enum excerpt), `LICENSE`.
- `[R-ghunt]` github.com/mxrch/GHunt, 5ee8939, 2026-04-10. Files read: `README.md`, module list, `LICENSE.md`.
- `[R-spiderfoot]` github.com/smicallef/spiderfoot, 0f815a2, 2023-11-05. Files read: `spiderfoot/event.py`, `spiderfoot/db.py`, `modules/sfp_haveibeenpwned.py`, `README.md`, `LICENSE`.
- `[R-reconng]` github.com/lanmaster53/recon-ng, 32b08fe, 2026-10-05. Files read: `recon/core/base.py`, `recon/core/framework.py`, `README.md`, `LICENSE`.
- `[R-harvester]` github.com/laramies/theHarvester, 9013218, 2026-12-12. Files read: `README.md`, `theHarvester/discovery/` listing, `LICENSE`.
- `[R-intelowl]` github.com/intelowlproject/IntelOwl, bf75e8b, 2026-09-02. Files read: `api_app/` listing, `api_app/analyzers_manager/observable_analyzers/` listing, `api_app/data_model_manager/models.py`, `LICENSE`.

### Web pages (fetched 2026-12-13; stored-copy date in brackets where the tool reported one)

- `[W-hibp-api]` https://haveibeenpwned.com/API/v3 [2026-12-12]
- `[W-hibp-sub]` https://haveibeenpwned.com/subscription [2026-12-13]
- `[W-hibp-kanon]` https://troyhunt.com/passkeys-k-anonymity-searches-massive-speed-enhancements-bulk-domain-verification-api (published 2026-03-30)
- `[W-drop-how]` https://privacy.ca.gov/drop/how-drop-works [2026-10-23]
- `[W-drop-proc]` https://privacy.ca.gov/drop-for-data-brokers/process-drop-requests/ [2026-10-25]
- `[W-drop-about]` https://privacy.ca.gov/drop/about-drop-and-the-delete-act/ [2026-11-24]
- `[W-drop-consumer]` https://www.consumer.drop.privacy.ca.gov [2026-10-03]
- `[W-iapp]` https://iapp.org/news/a/calprivacy-unpacks-drop-updates-on-consumer-participation-upcoming-enforcement [2026-10-25]
- `[W-manatt]` https://www.manatt.com/insights/newsletters/client-alert/california-s-first-of-its-kind-data-deletion-platform-goes-live-what-businesses-should-know [2026-12-13]
- `[W-fpf]` https://fpf.org/wp-content/uploads/2026/07/FPF-Data-Broker-Issue-Brief.pdf (July 2026)
- `[W-proton]` https://proton.me/de/blog/data-brokers-dont-delete-data (published 2026-12-05; summarises three 2025 studies)
- `[W-google-ray]` https://blog.google/products-and-platforms/products/search/results-about-you-government-id-numbers/ (2026-02-10)
- `[W-search-ray]` Search result headlines only, for example https://www.helpnetsecurity.com/2026/02/11/google-sensitive-personal-information-data-removal/ (not fetched)
- `[W-gh-scope]` https://docs.github.com/en/code-security/reference/secret-security/secret-scanning-scope [2026-11-21]
- `[W-search-gh]` Search result headline only: https://github.blog/security/application-security/next-evolution-github-advanced-security/ (not fetched)
- `[W-openosint]` https://pypi.org/project/openosint/ [2026-12-06]
- `[W-userscanner]` https://github.com/kaifcodec/user-scanner [2026-10-22] and the fork page https://github.com/knabe/user-scanner [2026-11-05]
- `[W-maxintel]` https://maxintel.org/username-osint-guide-2026.html (updated 2026-11-19)
- `[W-sfng]` https://pypi.org/project/spiderfoot-ng/ [2026-12-12]
- `[W-maltego]` https://support.maltego.com/en/support/solutions/articles/15000018947-what-is-maltego-graph-community-edition-ce- (modified 20 February, year not shown)
- `[W-optout]` https://pypi.org/project/optout/ (version 0.2.0, 2026-05-13)
- `[W-air]` https://github.com/stephenlthorn/auto-identity-remove [2026-10-25]
- `[W-eraser]` https://github.com/n0doubt/eraser (a fork of digisamroc/eraser) [2026-09-19]
- `[W-symerase]` https://pypi.org/project/openeraseme/ [2026-12-06]
- `[W-badbool]` https://github.com/yaelwrites/Big-Ass-Data-Broker-Opt-Out-List [2026-10-23]
