/** Reads contacts out of an uploaded spreadsheet for My Network. */

export type ContactType = "investor" | "founder";

export type SheetContact = {
  role: ContactType;
  name: string;
  firm_or_company: string;
  notes: string;
  email: string;
  linkedin_url: string;
  website: string;
  sector_focus: string;
  stage_focus: string;
  ticket_size: string;
  geography: string;
};

/** A sheet's cells, and where the clickable ones lead (same positions). */
export type Sheet = { rows: unknown[][]; links?: string[][] };

export type SheetResult = {
  contacts: SheetContact[];
  /** Rows the sheet marks as the type this account doesn't keep. */
  skipped: number;
};

const lc = (s: unknown) => String(s ?? "").toLowerCase().trim();
const cell = (row: unknown[], idx: number) => (idx >= 0 ? String(row[idx] ?? "").trim() : "");

/** "acme.vc" -> "https://acme.vc"; "" when it isn't a web address. */
export function toUrl(value: string): string {
  const v = value.trim();
  if (!v || /\s/.test(v)) return "";
  const url = /^https?:\/\//i.test(v) ? v : `https://${v}`;
  try {
    const u = new URL(url);
    return u.hostname.includes(".") && !u.username ? url : "";
  } catch {
    return "";
  }
}

/** What a "Type" cell says; null when it doesn't say, or says both. */
export function typeOf(value: string): ContactType | null {
  const v = lc(value);
  const founder = /founder|startup|start-up/.test(v);
  const investor = /investor|venture|\bvc\b|angel|fund\b|family office/.test(v);
  return founder === investor ? null : founder ? "founder" : "investor";
}

/**
 * `only` is the one type the account keeps (founders keep investors,
 * investors keep founders); null keeps both, for connectors.
 */
export function readSheets(sheets: Sheet[], only: ContactType | null): SheetResult {
  const contacts: SheetContact[] = [];
  const seen = new Set<string>();
  let skipped = 0;

  for (const { rows: raw, links = [] } of sheets) {
    if (raw.length < 2) continue;
    // The header is the first row with 3+ filled cells, within the first 5.
    const headerIdx = raw.slice(0, 5).findIndex((r) => r.filter((c) => String(c ?? "").trim() !== "").length >= 3);
    if (headerIdx === -1) continue;
    const hl = raw[headerIdx].map(lc);
    if (!hl.some((h) => ["name", "email", "firm", "company", "investor"].some((t) => h.includes(t)))) continue;

    const fi = (...terms: string[]) => hl.findIndex((h) => terms.some((t) => h.includes(t)));
    const col = {
      investorList: fi("investor", "funder", "vc", "backer"),
      name: fi("name", "contact"),
      firstName: hl.indexOf("first name"),
      lastName: hl.indexOf("last name"),
      firm: fi("firm", "fund", "company", "organisation", "organization", "startup"),
      email: fi("email", "e-mail", "mail"),
      linkedin: fi("linkedin"),
      website: fi("website", "url", "site"),
      sector: fi("sector", "industry", "focus", "vertical", "thesis"),
      stage: fi("stage", "round", "series"),
      ticket: fi("ticket", "check", "cheque", "size", "raised"),
      geo: fi("geo", "location", "country", "city", "region"),
      type: only ? fi("type", "category") : fi("role", "type"),
      title: fi("title", "position", "role"),
    };
    // A column of investors per row ("Investors: A, B and C") is a list of
    // names. For an investor's sheet it's who backed the startup: not a contact.
    let listCol = col.investorList;
    if (only === "founder") {
      listCol = -1;
    } else if (only === "investor" && listCol >= 0 && !/investors|funders|vcs|backers/.test(hl[listCol])) {
      // "Investor" is one contact per row, so keep its email and links.
      if (col.name === -1) col.name = listCol;
      listCol = -1;
    }

    for (let r = headerIdx + 1; r < raw.length; r++) {
      const row = raw[r];
      // A cell can show "Profile" or a name and hide the address behind it.
      const url = (idx: number) => toUrl(cell(row, idx)) || toUrl(links[r]?.[idx] ?? "");
      if (listCol >= 0) {
        for (const inv of cell(row, listCol).split(/,|;|\/| and /).map((s) => s.trim())) {
          const norm = inv.toLowerCase();
          if (inv.length < 2 || seen.has(norm) || norm.includes("unnamed") || norm.includes("undisclosed")) continue;
          seen.add(norm);
          contacts.push({
            role: "investor", name: inv, firm_or_company: inv, notes: "", email: "", linkedin_url: "",
            website: "", sector_focus: "", stage_focus: "", ticket_size: "", geography: "",
          });
        }
        continue;
      }

      const fullName = col.firstName >= 0 ? [cell(row, col.firstName), cell(row, col.lastName)].filter(Boolean).join(" ") : "";
      const name = fullName || cell(row, col.name) || cell(row, col.firm);
      if (!name || seen.has(name.toLowerCase())) continue;
      seen.add(name.toLowerCase());

      const marked = typeOf(cell(row, col.type));
      if (only && marked && marked !== only) {
        skipped++;
        continue;
      }
      // LinkedIn's own export puts the profile link under "URL".
      const site = url(col.website);
      const isLinkedin = (u: string) => /^https?:\/\/([\w-]+\.)*linkedin\.com\//i.test(u);
      const nameLink = toUrl(links[r]?.[col.name] ?? "");
      const title = col.title >= 0 && col.title !== col.type ? cell(row, col.title) : "";
      contacts.push({
        role: only ?? (/founder|startup/.test(lc(cell(row, col.type))) ? "founder" : "investor"),
        name,
        firm_or_company: cell(row, col.firm) || name,
        notes: title ? `Title: ${title}` : "",
        email: cell(row, col.email),
        linkedin_url: url(col.linkedin) || [site, nameLink].find(isLinkedin) || "",
        website: isLinkedin(site) ? "" : site,
        sector_focus: cell(row, col.sector),
        stage_focus: cell(row, col.stage),
        ticket_size: cell(row, col.ticket),
        geography: cell(row, col.geo),
      });
    }
  }
  return { contacts, skipped };
}
