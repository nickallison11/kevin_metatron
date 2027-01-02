# Test and bug log

One place for what was tested, which bugs were found, why they happened, and how they were fixed.
**Read this before testing or debugging. Add to it in the same commit as the fix.**

How to use it:
- **Bugs**: one row each. Status is `open`, `fixed (commit)`, or `not a bug`. "Live on" says where the fix runs.
- **Test runs**: date, version, what was covered, what was not, cost.
- **Debugging notes**: causes and traps that cost time once and should not again.

## Bugs

Found 2027-01-01 in the full end-to-end test on dev. All fixed 2027-01-01 in the commit that added this table ("fix: the 24 end-to-end test bugs"). Live on: dev since 2027-01-01 (fd6a457e, migration 0156). Prod: not yet.

How each fix was checked: **live** = real requests against a throwaway server and database, **unit** = cargo test, **look** = seen on screen, **AI** = needs a real Kevin answer.

| # | Bug | Cause | Fix | Checked |
|---|---|---|---|---|
| 1 | Two-factor could be skipped: the half-finished token after the password worked as a full sign-in | `require_user` accepted it | `identity.rs` refuses `two_fa_pending` tokens | live, unit |
| 2 | Two subscriptions, the older one ends: account fell to Free while the newer was paid | subscription id ignored | `stripe_billing.rs`: saved subscription stays in charge, the best other one takes over | live, unit. Taking over from Stripe's own list after the active one ends: not run |
| 3 | Pitches and pools still worked when suspended or signed out everywhere | own token check | both use `require_user` | live |
| 4 | Suspended accounts stayed in lists, public pages and search | no check in the SQL | `is_suspended` check everywhere | live (public list and page, search) |
| 5 | An intro nobody asked for could be accepted | request not required | 409 without a request | live |
| 6 | Emails visible before an intro was accepted | sent in lists and messages | only after accepting, and only if shared | live |
| 7 | Several clicks sent several intro emails | check and save were separate steps | claimed in one step | live, both directions |
| 8 | Kevin said "done" without saving (connector organisation, hiding a match, withdrawing) | no tools for it | tools `update_connector_profile`, `hide_match`; rule: say saved only after a tool did | live, AI |
| 9 | Wrong prices, someone else's score as your own, a call used as a reason against an intro | unclear context | context and rules reworded; prices in one shared file (`frontend/lib/prices.json`), and the server puts swapped euro/dollar plan prices right before a reply is sent or saved | AI: 7 of 8 right on 5e9f957e; the shared file and the check: automated tests, including the exact wrong reply |
| 10 | Search missed members and own matches | whole sentence searched as one text | words and places searched apart, own matches included | live, unit |
| 11 | Intro email argued against the match | gaps allowed in `intro_reasoning` | match prompt forbids it | AI, open |
| 12 | Kevin offered things he can't do; answered German in English | not in his rules | rules added; language rule moved to the end of the prompt | AI |
| 13 | Direct-message alerts never reached Telegram | text id read as a number | goes through `channel::alert_on` | live up to the saved alert; real Telegram not tested |
| 14 | Same contact name twice = error; CSV over the limit unclear; batch import ignored the limit | unique index on the name | 409 for real duplicates, namesakes allowed, imports report `over_limit` | live (add, CSV). Batch: code only |
| 15 | Yearly invoice saved as monthly | wrong fallback | period read from the invoice dates | unit |
| 16 | Deleting an account deleted invoices and spend, kept sent messages | cascades | migration 0156 and `clear_before_delete` | live |
| 17 | Emails shown as names, "your company" in emails, "1 new matches" | fallbacks | `public_name()`, `theirs`, plurals in the monthly report | live (names, messages); plural run directly |
| 18 | No input limits (2 MB text, negative or reversed cheques, NUL, bad links) | no checks | `input.rs`, `web_address` | live, unit |
| 19 | 0012025… and +12025… became two accounts | leading 00 kept | `phone_digits` | unit |
| 20 | Data export incomplete | parts missing | chats, matches, contacts, investor profile, invoices added | live |
| 21 | Older reset link still worked; opening the unsubscribe link unsubscribed | no clean-up; acted on GET | all links used up at once; a page with a button | live |
| 22 | GitHub icon invisible in light mode; WhatsApp step squeezed at 1100px; pitch "Done" at 1 of 7; unnamed deck switch | see fix | icon follows the text colour, step stacks, text follows the deck, switch named | look (login light and dark, dashboard 1100) |
| 23 | iPhone: chat bubbles at the screen edge after a theme switch | padding on the lazy list | content margins on the scroll view | look (dark to light in the simulator) |
| 24 | First week for a Pro founder cost $1.25 | full-size searches | search asks only for what is still missing | code only; a real search costs money |
| + | Failed-payment message always said "Basic" | fixed text | names the account's plan | code only |
| + | WhatsApp and Telegram intro text contained the founder's email | fixed text | says to reply on metatron | code only for investors outside metatron |

Found 2027-01-01 in the manual Telegram test on dev, fixed in the commit that added this row.

| # | Bug | Cause | Fix | Checked |
|---|---|---|---|---|
| 25 | A replaced deck stayed unread for good when the backend restarted during the reading, and Kevin kept using the old deck's text as if it were the new one | the startup retry only took decks without any text; the old text was kept on upload | `uploads.rs`: a new upload clears the old text; the startup retry also takes decks newer than their text | live (upload clears the text); retry seen on dev: the interrupted deck was read after the restart |
| 26 | Deleting a deck left its text in `profiles.deck_text`, and Kevin still got it | only the file and link were removed | `uploads.rs` clears the text too, also when a read finishes after the delete; migration 0157 clears what was left | live (delete). Delete during a read: code only |
| 27 | Match counts went out of date: an investor added a region and 8 founders kept reading "2 of their 3 criteria" | criteria were saved with the match and never worked out again | `match_criteria.rs` works them out again, without AI, when either side changed its details | unit, live |
| 28 | Members were matched with half-empty profiles, so totals were 2, 3 or 4; a missing raise read as a failed criterion | only company, one-liner, stage and sector were required, and nothing from investors | both sides need sector, stage, region and cheque size or raise before matching; the dashboard and Kevin ask for the rest; emails say what is missing. Investors outside metatron can still have fewer | unit, live |
| 29 | Investor emails showed the old Angel Score (FUSE-AI 78, new score 46) | missed when it was taken off the match cards | removed from the monthly and weekly investor emails | type check |
| 30 | Kevin could not save where an investor invests | field missing from his tool | `geographies` added to `update_investor_profile` | live |
| 31 | Adding a region through Kevin replaced the saved ones (his new field from bug 30); he also didn't see saved regions or cheque size | the tool wrote the list it was given | new places are added, `remove_geographies` drops one; both shown in his context | live |
| 32 | Team forms seemed to take no surname | the one name box was labelled "Name" | labelled "Full name" on the website and in both apps | type check; apps not rebuilt |
| 33 | Investors could give only one country under "Based in" | one `country` field | `countries` on the website, in both apps and through Kevin; `country` stays as the main one, so older app builds keep working | unit, live, type check, both apps built |

Not a bug: `javascript:` links were first reported as account takeover. React blocks them on the website. They are dropped on saving now anyway.

Open question for Nick: the cheque criterion counts as met when the investor's range is far below the round ($25K–150K for a $1M raise).

## Test runs

### 2027-01-02, new Angel Score everywhere on dev (e1c456ce, migration 0160), $0.44 (limit was $0.80)
- Changed: lists, match cards, startup page, emails, next step, MCP search and Kevin's context read the 15-question score (view `startup_scores`). Website reading, the old scoring and the old link points are gone. `angel_scores` is left in place, unused. A new score only when what the AI reads changed (`material_hash`), at most once per 10 minutes and 3 a day, and not while a new deck is being read.
- Free: `cargo test` 175 passed, web type check, iPhone and Android builds. 26 checks on a throwaway database without AI: 25 passed; the other (points per area for a paid account) was the test setup and was right on dev.
- Found and fixed before deploying: the new one-at-a-time lock blocked itself (`then_some` builds its value even when it isn't used; use `then`).
- Paid: 15 startups, one scoring each (3 readings), all answered. 12 got a score, 3 have too few answers. The 16th has no stage, so no call. Results: /root/paid_data/angel_scores_20270102 on KVM2.
- Seen on screen: startup page and Browse Startups (new numbers after its 5-minute cache).
- Not covered: the founder's own dashboard card on screen, both apps on screen, a real email, what Kevin says about the score.

### 2027-01-01, fit-only matching on dev (b6f18a27), $0.0075 (limit was $0.20)
- Changed: the Angel Score no longer picks or orders the startups an investor is matched with and no longer reaches the AI; the person's own saved LinkedIn line goes into the ranking; company links (website, LinkedIn, X, GitHub) on the startup page.
- Free: `cargo test` 171 passed, web type check, iPhone and Android builds. Random pick, 200 draws of 5 from 17 startups: score 29 picked 52 times, score 85 63 times.
- Paid, one run each: +founderpro2 got AI Fund (fit 100), +investor got Pouchers (fit 90, no Angel Score). Made-up raise, region, cheque and LinkedIn lines were added for the run; both accounts restored and compared with a backup.
- Not covered: whether a LinkedIn line changes a ranking; the new links on screen in the iPhone and Android apps.

### 2027-01-01, price fix on dev (5e9f957e), $0.102 (limit was $0.10)

- 8 price questions as +founder (Free) and +founderpro (Pro), in French, German and English: 7 right. 2 of the 10 planned were not asked (spending stop).
- Wrong (1): +founderpro, French, "19,99 €" for Basic monthly again (real: €17.99). Same question, same account as on 7ecd47f4. That earlier wrong answer was still in the same chat session and the new one is nearly word for word the same, so it was most likely copied, although the prompt says to ignore earlier prices. +founder, without the wrong answer in its chat, got the same question right. Fixed after this run in code (`backend/src/plan_prices.rs`), not with more prompt text: 168 tests pass, no AI needed.
- Spend: one Claude Sonnet answer on +founderpro cost $0.055, more than half the run. Plan for that in limits: the stop only checks before each question.

### 2027-01-01, language fix on dev (7ecd47f4), $0.05
7 messages (German, French, English, switching within one conversation) as +founder and +founderpro.
- Right: the language, 7 of 7.
- Wrong (1): in French, Basic was "19,99 €" a month (real: €17.99). Each price sentence held both currencies and Claude Haiku mixed them. Prices are now listed per currency (retested: see the run above).

### 2027-01-01, Kevin's answers on dev (fd6a457e), $0.07
12 messages through `/kevin/test-reply` as +founder, +founderpro, +investor, +connector.
- Right (11): Pro yearly in euros and dollars, no rand; hide Boro Capital and undo (the match is back in the database); own Angel Score; investor score called investor score; a call tomorrow is no reason to wait; can't withdraw a sent request; no reminders; where to delete the account; connector organisation really saved.
- Wrong (1): German question answered in English (bug 12). The rule moved to the end of the prompt (`LANGUAGE_NOTE`). Not yet retested with AI.
- Not covered: intro wording in new matches (bug 11; can start a $0.54 search).
- Restored: +connector organisation and country emptied again.

### 2027-01-01, dev after deploying fd6a457e, $0
- Passed: server running, migration 156 applied, no warnings at start; public list loads; pages that need sign-in, the AI connection, Stripe webhook and a bad unsubscribe link all refuse; website home, login, pricing load in light and dark without script errors, GitHub icon visible.
- Not covered: signed-in use on deployed dev, Kevin's own words (bugs 8, 9, 11, 12), real WhatsApp/Telegram.

### 2027-01-01, retest of the fixes (before deploying)
- `cargo test`: 164 passed. Website type check: clean. iPhone build: succeeds. Migration 0156 tried on a throwaway copy of the database structure.
- `scripts/live-check`: 55 of 55 pass, server cut off from the internet. Cost: $0.
- Not covered: Kevin's own words (needs AI), real WhatsApp/Telegram, Android, a real Stripe event, deployed dev.
- **Mistake:** the first 4 runs picked up production's settings (see the first debugging note). They sent about 30 emails through the real Resend account, mostly to made-up `@x.test` addresses, which bounce, and a few intro requests to the test inbox. No WhatsApp, no AI or lookup cost, no real data touched.

### 2027-01-01, full end-to-end test on dev (d9383574), $2.47
Passed:
- 120 page loads, all roles, desktop dark and phone light
- Sign-up checks, sign-in limits, reset tokens; 260 routes refuse anonymous use; admin refused; uploads checked
- Deck request, decline, approve; other people's contacts can't be changed; match links need sign-in
- Stripe checkout, upgrade, cancel, keep, forged webhooks; invoice about 2 seconds after payment, strangers get 404; AI budget by invoice dates
- Kevin: accepting an intro, investor profile, feedback, emoji, 60,000-character message, 20 a day on Free, prompt injection refused
- Outside intros: 7-day and 90-day limits. Connected AI: bad tokens and unsafe redirects refused

Not tested: real WhatsApp and Telegram, voice and photos, Android, iPhone sign-in and sign-up, Google/LinkedIn/GitHub sign-in, AI connection end to end.

## Debugging notes

- **A debug build on KVM2 loads production's settings.** In debug builds the app looks for `.env` in the parent folders and finds `/root/.env`, whatever you pass with `env -i`. `scripts/live-check/live.sh` puts an empty `.env` in its folder and blocks the internet. Never start a debug build there without both.
- **Restarting dev stops background work** (deck reading, covers). Before restarting, check that nobody is in the middle of a test.
- No Rust, node, Docker or Postgres on the Mac. Server checks: `scripts/live-check/cargo-on-kvm2.sh test`. A filter on the output can hide "command not found" or the totals: look for `exit 0` and `test result`.
- Live check: run `cargo-on-kvm2.sh build`, copy `live.py` and `live.sh` to `/tmp` on KVM2, run `bash /tmp/live.sh`. It makes and drops its own database.
- Website type check: `cd frontend && ~/.bun/bin/bun node_modules/typescript/bin/tsc --noEmit`. Errors in `.next/types` are left-over files.
- SQL functions: a variable with the same name as a column gives "column reference is ambiguous", only when the function runs, not when it is created.
- The automatic search for outside investors costs money ($0.54 per search). Count it in every estimate.
- Use the existing test accounts, never `+founderbasic` or `+investorbasic` (linked to real phones).
- With `INTRO_TEST_EMAIL` set, an investor's intro alert goes to the test account, so it is missing from the real one.
