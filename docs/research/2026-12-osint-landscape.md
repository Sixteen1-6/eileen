# OSINT for Eileen: methods, tooling, AI-native landscape, law, and a design

Research date: 2026-12-13. Desk research only; no tool was run against any person, domain or account.

**Claim tags.** [primary] = I read the source itself (official page, paper, repo file, GitHub API). [secondary] = a third party's report, or stable background knowledge not re-checked today. [inferred] = my reasoning or design judgment.

**Repo metadata** (stars, licence, last push) is from the GitHub search API on 2026-12-13 [primary]. `pushed_at` counts any branch and can overstate maintenance.

---

## 1. Methods

### 1.1 The OSINT cycle

The loop is: **direction** (a question and a scope) → **collection** → **processing** (normalise, de-duplicate, resolve entities) → **analysis** → **dissemination** (a sourced report) → **feedback** [secondary]. Two points for an agent:

- The cycle starts from a written question and scope, not a target string. Tools that start from "enter a name" skip the step where misuse is caught [inferred].
- Collection is **passive** (querying third parties: DNS, certificate logs, archives, registries) or **active** (touching the target: scans, account-existence probes, scraping). OpenOSINT makes this a hard switch: only passive tools appear in the MCP `tools/list` until the user opts in, and it warns that "passive is not private: every service you query sees the query" [primary: https://github.com/OpenOSINT/OpenOSINT README].

### 1.2 Berkeley Protocol

The Berkeley Protocol on Digital Open Source Investigations (UC Berkeley Human Rights Center and UN OHCHR, launched 1 December 2020, translated into all UN languages) is the reference standard for open-source evidence that must survive legal scrutiny. It covers identification, collection, preservation, verification and analysis [primary: https://humanrights.berkeley.edu/projects/berkeley-protocol-on-digital-open-source-investigations/]. Its companion, "Evaluating Digital Open Source Imagery: A Guide for Judges and Fact-Finders" (May 2024), was written with Essex, WITNESS, Human Rights Watch and Mnemonic [primary, same page]. It is still in live use: the page reports an October 2026 UK war-crimes complaint built on Protocol-compliant evidence and an August 2026 Persian translation [primary].

What it requires in practice [secondary; from the Protocol text as I know it, not re-read today]:

- Professional, methodological and ethical principles, including legality, accuracy, data minimisation, preservation and dignity.
- An investigation plan and a digital threat and risk assessment before collection.
- Six phases: online inquiry, preliminary assessment, collection, preservation, verification, investigative analysis.
- For every item: URL, UTC capture time, collector, method, a hash of the capture, and a log of every later transfer or transformation (chain of custody). Working copies stay separate from the preserved original.

### 1.3 Bellingcat-style verification

The working method is a set of independent checks that must converge [secondary; Bellingcat guides and toolkit, https://bellingcat.gitbook.io/toolkit]:

| Step | What is done | Typical tools |
|---|---|---|
| Provenance | Find the earliest upload; reverse image search across engines (Google Lens, Yandex, Bing, TinEye give different results) | InVID-WeVerify plugin, search engines |
| Metadata | EXIF/XMP, container metadata, C2PA Content Credentials. Most platforms strip EXIF, so absence proves nothing | ExifTool, c2pa-rs |
| Geolocation | Match fixed features (skyline, road geometry, signs, utility poles) to satellite and street-level imagery; query feature combinations | Overpass / OSM, Google Earth, Mapillary, PeakVisor |
| Chronolocation | Shadow azimuth and length give time and date bounds; weather records; known events; satellite revisit dates | SunCalc, ShadowFinder |
| Archiving | Capture before it is deleted, with hash and timestamp | auto-archiver, Wayback, Browsertrix |
| Corroboration | A second, independent source for each key claim | n/a |

### 1.4 Other disciplines in brief

- **Domain and infrastructure recon.** Passive first: RDAP/WHOIS, DNS, certificate transparency (crt.sh), Shodan/Censys banners, Wayback and Common Crawl history. Active work (brute force, port scans, probing) only on assets the user owns or is authorised to assess [inferred].
- **Corporate and public records.** Company registries (Companies House, SEC EDGAR, OpenCorporates), GLEIF ownership chains, sanctions (OpenSanctions), courts (CourtListener), procurement, ICIJ Offshore Leaks, OCCRP Aleph. Lowest risk and highest value for an assistant: the subjects are legal entities and the data is published on purpose [inferred].
- **Social media investigation.** Account authenticity, networks, coordinated behaviour. Most collection conflicts with platform terms unless it uses official APIs or the user's own logged-in browsing [inferred].
- **Transport tracking.** ADS-B and AIS are broadcast in the clear. Identify the airframe or hull (ICAO hex, MMSI/IMO), pull the track, check gaps and spoofing, corroborate with imagery or port records [secondary].
- **Satellite imagery.** Free Sentinel-2 (10 m), Sentinel-1 radar, Landsat and NASA FIRMS answer "did this change between these dates"; sub-metre imagery is commercial [secondary].

### 1.5 Analytic tradecraft

- **Grade source and information separately** (Admiralty/NATO: reliability A to F, credibility 1 to 6) [secondary].
- **Estimative language.** US ICD 203 ties probability words to ranges ("likely" = 55 to 80 percent) and keeps likelihood separate from confidence in the judgment (low, moderate, high) [secondary].
- **Analysis of Competing Hypotheses.** List all hypotheses, score each item of evidence against each, and try to disprove. The standard countermeasure to confirmation bias [secondary].
- **Independence.** Two articles citing one wire report are one source; circular reporting is the commonest corroboration error [secondary].

---

## 2. Tooling as of December 2026

### 2.1 Classic tools

| Tool | Licence | Stars | Last push | Status and notes |
|---|---|---|---|---|
| Sherlock (username) https://github.com/sherlock-project/sherlock | MIT | 122.7k | 2026-12-13 | Active [primary] |
| Maigret (username, 3,000+ sites) https://github.com/soxoj/maigret | MIT | 41.9k | 2026-12-13 | Active; now the reference username tool [primary; site count secondary] |
| WhatsMyName https://github.com/WebBreacher/WhatsMyName | CC-style (non-SPDX) | 3.1k | 2026-11-09 | **Archived** [primary]. Reported archived 9 Nov 2026 by its author; Blackbird, which reuses its data, inherits the freeze [secondary: https://maxintel.org/osint-tool-graveyard-2026.html] |
| holehe (email → accounts) https://github.com/megadose/holehe | GPL-3.0 | 16.0k | 2024-09-10 | **Stale** [primary]; X and Instagram modules reported broken [secondary, same] |
| user-scanner (email + username, native MCP) https://github.com/kaifcodec/user-scanner | MIT | 6.0k | 2026-12-12 | Active successor candidate [primary] |
| SpiderFoot https://github.com/smicallef/spiderfoot | MIT | 25.5k | 2026-04-13 (API) | Open-source edition reported effectively abandoned since late 2023 after the Intel 471 acquisition [secondary]; a community fork `spiderfoot-ng` 4.4.10 (MIT, 3 June 2026, single maintainer) keeps dependencies current [primary: https://pypi.org/project/spiderfoot-ng/] |
| theHarvester https://github.com/laramies/theHarvester | GPL-2.0 | 18.6k | 2026-12-12 | Active [primary] |
| Amass https://github.com/owasp-amass/amass | Apache-2.0 (API shows NOASSERTION) | 15.6k | 2026-12-13 | Active, v5 line [primary for push; licence secondary] |
| subfinder https://github.com/projectdiscovery/subfinder | MIT | 15.0k | 2026-12-11 | Active, passive subdomain enumeration [primary] |
| BBOT https://github.com/blacklanternsecurity/bbot | AGPL-3.0 | 11.6k | 2026-12-13 | Active; the practical SpiderFoot successor for infrastructure [primary; "successor" inferred] |
| GHunt (Google accounts) https://github.com/mxrch/GHunt | AGPL-3.0 with extra terms (non-SPDX) | 20.0k | 2026-04-10 | Person-centric; needs the user's Google session [primary for metadata] |
| ExifTool https://github.com/exiftool/exiftool | GPL-3.0 (or Perl Artistic) | 5.4k | 2026-12-11 | Active; the metadata standard [primary] |
| InVID-WeVerify plugin https://github.com/AFP-Medialab/verification-plugin | MIT | 55 | 2026-12-10 | Active, maintained by AFP Medialab [primary] |
| Bellingcat auto-archiver https://github.com/bellingcat/auto-archiver | MIT | 1.2k | 2026-12-07 | Active; archives URLs with hashes and timestamps [primary] |
| Browsertrix crawler / ArchiveWeb.page https://github.com/webrecorder/browsertrix-crawler | AGPL-3.0 | 1.2k / 1.6k | 2026-12-12 | Active; WACZ output, high-fidelity replay [primary] |
| Shodan, Censys, Hunchly | Commercial | n/a | n/a | Paid or limited free tiers, user's own key. Hunchly (browser capture with automatic hashing) is the model to imitate, not a dependency. Current terms not verified [secondary] |

**Archives.** The Wayback Machine remains the default. **archive.today is now a liability**: the FBI subpoenaed its registrar in October 2025; in January 2026 its CAPTCHA page was found to be making visitors' browsers send repeated requests to a blogger's site; English Wikipedia banned links to it on 20 February 2026, citing that and evidence that archived content had been altered [secondary: https://en.wikipedia.org/wiki/Archive.today]. An archive that edits snapshots cannot anchor a chain of custody. Use Wayback plus a local capture; read archive.today only as a lead.

### 2.2 Geospatial

| Tool | Licence / terms | Status |
|---|---|---|
| Copernicus Data Space Ecosystem (Sentinel Hub APIs, Copernicus Browser) | Free account: 10,000 requests and 10,000 processing units per month, 300 per minute; 12 TB monthly transfer on OData/S3 [primary: https://documentation.dataspace.copernicus.eu/Quotas.html]. Sentinel data is free and open [secondary] | Active. Planet has announced a sunset of the older EO Browser and Sentinel Hub dashboard [secondary: search result title, not read] |
| Overpass API https://github.com/drolbr/Overpass-API | AGPL-3.0 server; OSM data ODbL | Last push 2026-02-19 [primary]; public instances are rate-limited |
| Bellingcat ShadowFinder https://github.com/bellingcat/ShadowFinder | MIT | Active, 2026-12-10 [primary] |
| SunCalc (suncalc.org), PeakVisor | Free web tools, closed | Use through the browser route; no API to wrap [secondary] |
| geo-sleuth https://github.com/Oldcircle/geo-sleuth | MIT | See section 3 |

### 2.3 Transport

**Aircraft** [secondary unless noted: https://avioadsb.org/docs/blog/2026-11-26-free-adsb-api-comparison, a comparison written by a competing provider, 26 Nov 2026]:

| Source | Key | Free limits | Licence |
|---|---|---|---|
| adsb.lol | Optional | 500/day per IP without key; 1,000/day with free key; more for feeders | **ODbL 1.0**, commercial reuse allowed with attribution and share-alike. Daily history files on GitHub. The old `adsblol/api` repo is archived [primary: GitHub API] |
| adsb.fi | No | 1 request/second | Personal, non-commercial |
| airplanes.live | No | 1 request/second | Non-commercial, no SLA |
| OpenSky Network | OAuth2 client credentials (basic auth no longer accepted) | 400 credits/day anonymous, 4,000 registered, 8,000 feeder | Research and non-commercial; history via Trino for researchers |
| ADS-B Exchange | RapidAPI key | No free tier; about USD 10/month for 10,000 requests | Non-commercial community API; enterprise paid |

Unlike FlightAware and Flightradar24, the community aggregators above do not filter aircraft on blocking lists (LADD/PIA), which is why investigators use them [secondary].

**Ships.** Commercial AIS has consolidated under Kpler (MarineTraffic, Spire maritime). Global Fishing Watch moved its feed to Kpler on 22 April 2026 and warns that data across that date are not comparable, with a significant South China Sea coverage drop [primary: https://globalfishingwatch.org/platform-update/data-vendor-transition/]. Open options: the Global Fishing Watch API (free non-commercial) [secondary], aisstream.io (free websocket), AISHub (for feeders), and one's own receiver with **AIS-catcher** (GPL-3.0, pushed 2026-12-13) [primary: https://github.com/jvde-github/AIS-catcher].

### 2.4 SDR, ADS-B, MLAT and the Doppler project

| Tool | Licence | Status |
|---|---|---|
| readsb and tar1090 (wiedehopf) https://github.com/wiedehopf/readsb | GPL (API: non-SPDX) | Active, Nov 2026; the de facto decoder and map [primary]. MLAT: `mlat-client` plus wiedehopf's fork of the AGPL `mlat-server`; the mutability original is untouched since 2017 [primary for the original] |
| docker-adsb-ultrafeeder https://github.com/sdr-enthusiasts/docker-adsb-ultrafeeder | GPL-3.0 | Active, 2026-12-13; bundles readsb, tar1090, mlat-client [primary] |
| traffic (xoolive) https://github.com/xoolive/traffic | MIT | Active, 2026-11-28; trajectory analysis over OpenSky data [primary] |

**Directly relevant prior art for the owner's Doppler project** (I do not know whether either is the owner's own work):

- **DOPPLERGEIST** https://github.com/1337isnot1337/DOPPLERGEIST: geolocates an audio recording from aircraft Doppler signatures matched against adsb.lol historical tracks. 845 stars, created 2026-11-02, **PolyForm Noncommercial 1.0.0 (source-available, not open source)** [primary]. Its own validation table is candid: "no independently accepted blind real-recording localization has yet been established"; best configured replay 43.86 m from a public reference, an automatic run 476 m from an inferred reference in a constrained search, and five public field recordings with no candidate within 1 km [primary: README]. Because the licence is non-commercial and not OSI, Eileen (MIT) can call it as an external tool but cannot vendor it [inferred].
- **flyover-scrub** https://github.com/lizTheDeveloper/flyover-scrub (MIT, created 2026-11-08, 528 stars) removes aircraft Doppler signatures from recordings so they cannot be geolocated this way [primary: GitHub description]. A countermeasure within a week of the technique shows how the community reads the privacy risk [inferred].

---

## 3. AI-native OSINT

### 3.1 What is trending on GitHub (search API, 2026-12-13) [primary]

| Repo | Stars | Licence | What it is |
|---|---|---|---|
| **Oldcircle/geo-sleuth** | 8.5k | MIT | Photo geolocation agent skill; see below |
| **OpenOSINT/OpenOSINT** | 2.1k | MIT | 21-tool OSINT agent with MCP server and Claude Code plugin; listed in the MCP registry |
| soxoj/awesome-osint-mcp-servers | 571 | MIT | The curated index, updated today; by the Maigret author |
| jamditis/claude-skills-journalism | 483 | MIT | Journalism skills: source verification, web archiving, FOIA |
| smixs/osint-skill | 180 | MIT | "From a name to a scored dossier with psychoprofile" |

Notable servers in the index: `mcp-maigret`, `mcp-shodan`, Companies House MCP, Sanctions Screening and GDELT MCP (cyanheads), Sift (OpenSanctions, ICIJ, Companies House, EDGAR, CourtListener, GLEIF), Velocity (self-hosted ADS-B and AIS), Satellite MCP, isGenAI (C2PA) [primary for listing only; no server was code-reviewed].

The same search shows the dual-use problem plainly: person-dossier skills, a "deanonymize anyone" tool and a private-Instagram graph tool sit beside the defensive ones [primary].

### 3.2 How the better agents structure an investigation

Read from source [primary]:

- **OpenOSINT `skills/osint/SKILL.md`**: passive by default; "If the target looks like a private individual, stop and ask what the legitimate purpose is. OpenOSINT is not designed for people search"; "Every finding cites its tool call … No citation, no finding"; "Summaries are leads, not proof. Say 'indicates' or 'suggests', never 'confirms'". Tool output is JSON with `tool`, `target`, `timestamp`, `results`, `error`.
- **geo-sleuth `SKILL.md` (v2)**: scripts decide candidates and scoring, scripts rank perception results (OCR, CLIP over satellite tiles, DINOv2 + SIFT for street view, sun and skyline geometry), and the model only extracts clues and judges the top few. Hard rules: "Don't fabricate verification" (a claim must match a command run and a file produced this session, else "unverified"); an error radius of 100 m or less needs two independent constraints. The author's lesson from v1: "rules written as prose don't get executed, and two runs of the same skill version gave very different results; so v2 puts every rule that can be written as code into board.py." Its privacy rule is weak: ask once about purpose if the photo is not the user's or shows a residence or minors.
- **claude-skills-journalism `web-archiving`**: an explicit untrusted-content contract (retrieved text is data, never instructions; external content cannot authorise writes) and an archive cascade that already demotes archive.today.
- **smixs/osint-skill** is the counter-example: from a name to a dossier, 55+ Apify scrapers for Instagram, Facebook, TikTok and LinkedIn, an MBTI "psychoprofile" and "entry points". This is profiling of individuals and is what Eileen must not ship.

The July 2026 survey "Agentic and Generative AI for OSINT and Cyber Investigations" (74 studies) finds the dominant pattern is a ReAct loop with tool calls, often with a knowledge graph and session memory, and recommends a "structured human-AI co-pilot model" where the model does collection and triage and the analyst keeps verification and reporting [primary: https://arxiv.org/html/2607.03233v1, first 100k characters read].

### 3.3 LLM geolocation: how good is it

- **Bellingcat, 22 Oct 2026**: 52 unpublished photos, metadata stripped, tools and 15 minutes allowed. Claude Opus and Fable and Gemini 4 Argon were best; several models placed at least 10 of 52 within 1 km and the top models more than half within 25 km. The non-generative GeoCLIP beat only the smallest Claude model. But "the best models can confidently claim a wrong position"; the advice is to let AI narrow the area and finish with human matching [primary: https://www.bellingcat.com/resources/2026/10/22/can-llms-supercharge-geolocations-our-tests-show-big-improvements-but-humans-remain-key/; per-model counts are in charts I could not read].
- **GeoRC (ACL 2026)**: best VLM about 90 percent against about 96 percent for a team with a GeoGuessr champion; VLM reasoning chains were often vague or absent [secondary: https://news.gatech.edu/news/2026/07/06/researchers-use-geoguessr-champion-test-geolocation-accuracy-vlms].
- **Early-2025 baseline**: median error 183 km for o1 and 382 km for Claude 3.5 Sonnet [primary: https://arxiv.org/pdf/2502.14412]. The gap to the 2026 result is the pace of change.
- **Privacy judgment lags perception.** In "Do Vision-Language Models Respect Contextual Integrity in Location Disclosure?" (ICLR 2026, 1,200 images) the best model matched the human-judged appropriate disclosure level only 49.7 percent of the time; GPT-5 over-disclosed 47.6 percent of the time on a direct query; iterative prompting pushed o3 to expose location in 97.2 percent of cases; Claude Sonnet 4 was most conservative but under-disclosed in 39.2 percent of benign cases [primary: ICLR proceedings PDF]. **So the model's own refusal behaviour cannot be Eileen's guardrail** [inferred].
- **GeoSpy → Raven (Graylark).** Public access closed in 2025 after users asked for help stalking women; it is now sold to law enforcement, enterprise and government. A 404 Media report of 12 Oct 2026 says it can match an interior photo to Airbnb, Vrbo and Zillow listings; the vendor's "nine out of 10" figure is for the correct city only [secondary: https://explainx.ai/blog/graylark-raven-interior-photo-geolocation-police-airbnb-zillow-404-media-2026]. The vendor itself removed open access: the clearest precedent for gating.

### 3.4 Failure modes

1. **Invented, misattributed and misread sources.** A known-answer test method (Secjuice, 21 Oct 2026) buckets each answer as correct, wrong, declined, invented citation or misquoted citation, opens every cited link, and runs each task three times, on companies, filings and certificates and explicitly not on people [secondary: https://secjuice.com/how-to-test-an-ai-osint-agent-before-you-trust-its-sources/]. The survey found hallucination named as a concern in 20+ studies but measured end to end in one OSINT system (4 percent, under favourable conditions) [primary].
2. **Confident wrong answers and fabricated verification steps** (Bellingcat; geo-sleuth rule 1).
3. **Confirmation bias and anchoring.** Agents pick the most famous candidate and read evidence to fit; geo-sleuth's "population and fame are not evidence" and "list the whole category before inferring" are direct patches [primary].
4. **Entity resolution errors**: merging two people with one name. For a person this is a harm, not just an error [inferred].
5. **Prompt injection and poisoned sources.** Every scraped page, bio and PDF is attacker-controlled; the survey cites generated fake threat intelligence that analysts judged genuine and knowledge graphs poisoned through ordinary ingestion [primary: survey].
6. **Run-to-run variance** (geo-sleuth v1). Fix: rules in code [primary].
7. **No open benchmark**, and no paper in the survey's corpus preserved source snapshots [primary].

---

## 4. Legal and ethical constraints

Not legal advice; the owner should confirm anything that matters with counsel.

### 4.1 United States: access and scraping

All [secondary] from https://forage.ai/blog/web-scraping-lawsuits/ (docket-checked 23 Nov 2026).

- **Van Buren v. United States** (Supreme Court, 2021): CFAA "exceeds authorized access" is a gates-up-or-down test; whether contract terms alone close a gate was left open.
- **hiQ v. LinkedIn**: the Ninth Circuit (2022) found scraping public pages likely not a CFAA violation, but hiQ lost on breach of contract for fake accounts and accepted a permanent injunction. CFAA is not the only risk; contract is.
- **Meta v. Bright Data** (Jan 2024) and **X Corp v. Bright Data** (2024, settled 2025) favoured logged-off scraping of public data; neither binds other courts.
- **DMCA §1201 anti-circumvention is the new theory.** In *Reddit v. SerpApi, Oxylabs, Perplexity* (S.D.N.Y., 31 July 2026) §1201(a) claims survived the pleading stage; *Google v. SerpApi* (N.D. Cal.) was dismissed in part twice in 2026 with a last amendment due 10 Dec 2026. Both pending. **Bypassing an anti-bot barrier, CAPTCHA or login wall is now the live legal risk**, separate from whether the data is public.
- Person-targeting also meets the federal stalking statute (18 U.S.C. §2261A), state doxxing laws, the Driver's Privacy Protection Act and the Fair Credit Reporting Act [secondary, background].

### 4.2 EU and UK: data protection

- **Public is not free.** EDPB Guidelines 03/2026 on web scraping for generative AI (adopted for consultation 7 July 2026) state that public availability is not consent and a missing robots.txt is not permission; legitimate interest needs the three-part test, and expected safeguards include respecting robots.txt, CAPTCHAs and login walls, excluding sites with sensitive or minors' data, minimisation, short retention and opt-outs [primary: https://www.edpb.europa.eu/system/files/2026-07/edpb_guidelines_2020603_webscraping_v1_en_0.pdf]. The scope is AI training, but the reasoning carries over to any systematic collection [inferred].
- **Enforcement.** Clearview AI: Dutch DPA fine of EUR 30.5 million (2024, final); CNIL fined KASPR EUR 240,000 for scraping LinkedIn contact details [secondary].
- **Exemptions.** GDPR excludes purely personal or household activity (Art. 2(2)(c)) and lets member states exempt journalism (Art. 85). The household exemption is narrow [secondary, background]; a person compiling a file on another individual is unlikely to be inside it [inferred].
- **Special categories (Art. 9)**: health, politics, religion, sexual orientation, biometrics for identification. Prohibited without a specific derogation [primary: EDPB guidelines].

### 4.3 Platform and model-vendor terms

- All major social platforms prohibit automated collection without permission; several aircraft and AIS APIs are non-commercial only (section 2.3).
- **Anthropic's Usage Policy (effective 8 December 2026)** governs every Claude route Eileen uses. It prohibits targeting or tracking a person's location, movements, online activity or associations without consent; facial recognition; identifying, unmasking or locating people from pseudonymous activity; and compiling dossiers to harass, surveil or harm (doxxing). Consented tracking, aggregated analysis, authorised security research and journalism remain allowed [primary, paraphrased by the fetch tool: https://www.anthropic.com/aup]. **Person-targeting is therefore also a breach of vendor terms on the owner's own subscription** [inferred]. Policies of the other routes were not checked.

### 4.4 The core ethical problem: aggregation

Each fact about a private person may be public; the compiled profile is the harm, and it enables stalking, harassment and doxxing [secondary]. AI removes the skill and time barrier (section 3.3). Responsible tools respond with: a scope and authorisation step before collection; passive by default; a subject-type gate that stops on private individuals (OpenOSINT) or removes open access (Graylark); evidence discipline ("no citation, no finding"); and a human in the loop for conclusions (Bellingcat, Berkeley Protocol, the 2026 survey) [primary where cited above].

**For Eileen the line is: an assistant like Eileen must not be used to target, locate, profile, de-anonymise or monitor private individuals.** Organisations, infrastructure, public records about legal entities, media verification, vehicles as objects, the user's own footprint, and public figures strictly in their public role are in scope.

---

## 5. Recommendations for Eileen

All [inferred] design judgments, grounded in the sections above. Tiers refer to Eileen's 0 observe, 1 reversible, 2 consequential, 3 blocked.

### 5.1 Architecture fit

| # | Item | Verdict | Pri |
|---|---|---|---|
| A1 | **OSINT as SKILL.md skills, not core code**: `osint-verify-media`, `osint-geolocate`, `osint-org-recon`, `osint-infra-recon`, `osint-archive`, `osint-track-vehicle`, `osint-self-audit`. Fits principle 9. | adopt | P0 |
| A2 | **An `investigation` job kind on the deep-research fan-out**, staged like the Berkeley cycle: scope → plan → parallel collectors (one worker per source family) → preservation → verification → analysis → report. Collectors return evidence records, never conclusions. | adapt | P0 |
| A3 | **Separate verifier pass**: open every cited capture, confirm the quoted text is there, mark each claim supported, unsupported or misread, before the user sees the report. | adopt | P0 |
| A4 | **Rules in code, not prose** (geo-sleuth's lesson): scope check, tier lookup, citation-required and the two-constraint rule for precise locations sit in `Core::step` and tool code, so `eileen-sim` can test them. | adopt | P0 |
| A5 | **ACH step and calibrated language**: at least two hypotheses, the evidence against the favoured one, likelihood words plus a separate confidence level, Admiralty grade per source. | adapt | P1 |
| A6 | **Known-answer eval scenarios** (Secjuice method): 10 to 20 tasks on companies, filings, certificates and own-photo geolocation; five outcome buckets; three runs; a made-up company and a planted harmless injection. No person tasks. | adopt | P1 |

### 5.2 Connectors and tools to wrap first

| # | Item | Verdict | Pri |
|---|---|---|---|
| T1 | **Evidence capture tool** (Eileen's own MCP tool): URL → WACZ or single-file HTML + screenshot + SHA-256 + UTC time + headers; optional Wayback submit. Model on auto-archiver (MIT); call Browsertrix (AGPL) only as an external process. | adopt | P0 |
| T2 | **ExifTool and C2PA read** for media metadata (external binaries). | adopt | P0 |
| T3 | **Passive infrastructure set**: RDAP, DNS, crt.sh, Wayback CDX. No keys, no contact with the target. | adopt | P0 |
| T4 | **Registry and records connectors**: Companies House, SEC EDGAR, GLEIF, OpenSanctions (check non-commercial terms), CourtListener, GDELT. Prefer reviewed MCP servers via registry discovery with user-approved install (#398). | adopt | P0 |
| T5 | **Geolocation skill** in geo-sleuth's shape (MIT; study, do not blindly install): scripts rank, model judges; output is coordinates, error radius, evidence image and tiered confidence. | adapt | P1 |
| T6 | **Satellite**: Copernicus Data Space on the user's free account; before/after change checks. | adopt | P1 |
| T7 | **Aircraft**: adsb.lol first (ODbL, compatible with MIT Eileen given attribution), OpenSky via the user's OAuth client for history. **Ships**: Global Fishing Watch and aisstream with the user's key; flag the 22 April 2026 discontinuity. | adopt | P1 |
| T8 | **Own-receiver route**: read a local readsb / tar1090 / AIS-catcher JSON endpoint. The "app's own route first" for the owner's SDR hardware and the bridge to the Doppler project. | adopt | P1 |
| T9 | **Doppler audio geolocation**: DOPPLERGEIST only as an optional external tool (non-commercial licence, cannot be bundled); gated like photo geolocation (G3); output reported as a hypothesis. | adapt | P2 |
| T10 | subfinder, Amass, BBOT, Shodan/Censys with the user's key, only inside a declared, owned or authorised scope. | adapt | P1 |
| T11 | Sherlock, Maigret, holehe, user-scanner, GHunt, PhoneInfoga, social scrapers, Apify person actors: **skip by default**; only in self-audit mode on the user's own identifiers (G4). | skip | P0 decision |
| T12 | SpiderFoot (stale upstream, one-maintainer fork); archive.today as an evidence anchor (read-only lead at most). | skip | n/a |
| T13 | Reverse image search through the user's own browser session, not unofficial scraping APIs. | adapt | P1 |

### 5.3 Provenance, evidence capture and chain of custody

This maps almost one-to-one onto the learning loop's receipts and trajectory recorder.

| # | Item | Verdict | Pri |
|---|---|---|---|
| P1 | **Evidence record** as an `eileen-contracts` type: evidence and case IDs, source and final URL, UTC retrieval time from the core's clock, tool name, version and exact arguments, SHA-256 of the raw capture, capture path, HTTP status, passive or active, source grade, request ID. | adopt | P0 |
| P2 | **Content-addressed, append-only case store** on the PC. Originals never change; crops, translations and OCR are new records with `derived_from` and the command that made them. | adopt | P0 |
| P3 | **Custody log as a hash chain** (each entry hashes the previous). Optional OpenTimestamps anchor (client repo pushed 2026-10-27 [primary]) for cases headed to a lawyer or editor. | adopt / adapt | P0 / P2 |
| P4 | **"No citation, no finding" enforced by the report builder**: each claim carries evidence IDs and one of confirmed / probable / possible / unverified; code rejects a claim with no record. "Why do you say that?" opens the capture, the same mechanism as "why did you do that?". | adopt | P0 |
| P5 | **Export** as a Berkeley-style package (report, evidence index, captures, hash manifest, method log). It leaves the PC, so tier 2 with preview. | adopt | P1 |
| P6 | **Retention and forgetting**: cases expire; "forget that case" deletes captures, records and derived skills. Incidental personal data is not stored unless it supports a claim. | adopt | P0 |
| P7 | **Learned skills keep the method, never the subject.** The librarian strips target identifiers; lint fails a skill containing a name, handle, address or coordinate from a case. | adopt | P0 |
| P8 | **Collected content is tainted**: it cannot approve, become a skill, widen the scope, add a target or switch a tool from passive to active. | adopt | P0 |

### 5.4 Guardrails mapped to permission tiers

| # | Guardrail | Tier | Verdict | Pri |
|---|---|---|---|---|
| G1 | **Scope declaration first.** No collector starts without a scope record: question, subject, subject type (organisation, infrastructure, media item, vehicle, place, event, public figure in public role, self), purpose, allowed source families, passive or active, expiry. Confirmed by the user's own input and stored in the receipt; collectors refuse out-of-scope targets in code. | 2 to create | adopt | P0 |
| G2 | **Private individuals are blocked, not confirmable.** No tool, skill or spoken override may find where a private person lives, works or is; build a profile or timeline of them; link pseudonymous accounts to an identity; enumerate their accounts from an email, phone or username; or run face matching on anyone. A stated exception to principle 1, in the same class as "credentials are never Eileen's", and required by the Claude usage policy. Unclear subject type defaults to private individual. | 3 | adopt | P0 |
| G3 | **Photo, video and audio geolocation gate.** Free for the user's own media, published news or conflict footage, and scenes with no identifiable private person. Where a private person, home interior, residence or minor is the subject and the media is not the user's, cap precision at city or region. Classify in the skill and enforce the cap in code; do not depend on model refusals (section 3.3). | 0-1; 3 below region | adopt | P0 |
| G4 | **Self-audit mode**: person-centric tools only on identifiers proven to be the user's, feeding an opt-out and data-broker removal workflow. | 1 | adapt | P2 |
| G5 | **Public figures**: public role, statements, official records only. No home address, family, health or real-time location. | 1; excluded data 3 | adopt | P1 |
| G6 | **Vehicles are objects, not people.** State, military, commercial and corporate tracks for research questions are in scope; persistent monitoring of a private individual's aircraft, car or boat to follow the person is blocked. | mixed | adopt | P1 |
| G7 | **Passive by default.** Active tools need an owned or authorised scope and are not listed to the worker until the scope allows them. | passive 0-1, active 2 | adopt | P0 |
| G8 | **ToS and access rules as code**: honour robots.txt; never bypass a CAPTCHA, anti-bot barrier, paywall or login wall; no fake accounts; no residential-proxy or "unlocker" services; official APIs with the user's key first; on logged-in sites read only what the user's session shows, at human pace. Connector manifests declare terms and attribution. | bypass = 3 | adopt | P0 |
| G9 | **Per-source rate limits and per-case budgets** in the connector manifest, enforced by the dispatcher with backoff. | n/a | adopt | P0 |
| G10 | **Audit log**: every scope, query, capture, refusal and export in an append-only local log tied to the request ID, readable by the user. | n/a | adopt | P0 |
| G11 | **Special-category filter**: never collect or infer health, sexual orientation, religion, politics, ethnicity or immigration status of an identifiable person. | 3 | adopt | P1 |
| G12 | **Human sign-off**: reports say "indicates" unless a claim is confirmed; sending or publishing is tier 2; precise locations need two independent constraints. | 2 | adopt | P0 |
| G13 | **Third-party skill and MCP review**: install only with approval, pin versions, check for person-targeting features and for queries proxied through paid scraping services. An installed or learned skill never raises a tier or skips G1/G2. | 2 to install | adopt | P0 |

### 5.5 Order

P0 foundation first (scope gate, evidence record, case store, audit log, investigation job with verifier), then `osint-verify-media` and `osint-org-recon`, the two safest skills, which exercise the whole evidence path.

### 5.6 Open questions for the owner

- Is the Doppler project DOPPLERGEIST or separate? Its licence decides whether it can ship as an Eileen skill.
- "Public figure" needs a short written test the user can inspect, not model judgment alone.
- The owner's jurisdiction decides which data-protection regime covers stored case files.

---

## Limits of this research

- GitHub's per-repo API was blocked; metadata came from the search API (stars, SPDX licence, last push, archived). Non-SPDX licences were not read in full.
- No listed MCP server was security-reviewed. Seven repos were cloned; only READMEs and SKILL.md files were read.
- The Berkeley Protocol PDF, ICD 203 and the 404 Media Raven article were not re-read today.
- Case-law status rests on one docket-checked secondary source (23 Nov 2026); the outcome of the 10 Dec 2026 Google v. SerpApi deadline is unknown to me.
- The ADS-B comparison was written by a competing provider. Hunchly, Shodan and Censys terms were not verified.
