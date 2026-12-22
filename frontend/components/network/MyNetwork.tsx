"use client";

import { UpgradeButton } from "@/components/upgrade/UpgradeProvider";
import {
  type ChangeEvent,
  FormEvent,
  Suspense,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { useRouter, useSearchParams } from "next/navigation";
import * as XLSX from "xlsx";
import { API_BASE, authHeaders, authJsonHeaders } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import MetatronLoader from "@/components/MetatronLoader";
import { readSheets, type SheetContact } from "@/lib/networkSheet";
import { REACH_LABEL, ReachOut, type ReachOuts, type ReachStatus } from "@/components/network/ReachOut";
import { webHref } from "@/lib/webAddress";

type TypeCheck = "investor" | "founder" | "both" | "neither" | "unclear";

type Contact = {
  id: string;
  role: "investor" | "founder";
  name: string;
  email: string | null;
  firm_or_company: string | null;
  linkedin_url: string | null;
  website: string | null;
  sector_focus: string | null;
  stage_focus: string | null;
  ticket_size: string | null;
  geography: string | null;
  one_liner: string | null;
  notes: string | null;
  invited_at: string | null;
  joined_user_id: string | null;
  created_at: string;
  type_check: TypeCheck | null;
  type_reason: string | null;
  type_confirmed: boolean;
};

type StagedContact = {
  id: string;
  role: "investor" | "founder";
  name: string;
  firm_or_company: string | null;
  raw_notes: string | null;
  contact_name: string | null;
  email: string | null;
  linkedin_url: string | null;
  website: string | null;
  sector_focus: string | null;
  stage_focus: string | null;
  ticket_size: string | null;
  geography: string | null;
  one_liner: string | null;
  status: "pending" | "enriching" | "enriched" | "failed";
  enrichment_error: string | null;
  created_at: string;
  enriched_at: string | null;
  type_check: TypeCheck | null;
  type_reason: string | null;
};

type AdminUserOption = {
  id: string;
  email: string;
  role: string;
};

const STAGING_STATUS_RANK: Record<StagedContact["status"], number> = {
  enriched: 0,
  enriching: 1,
  pending: 2,
  failed: 3,
};

function parseRecentStagingFromApi(raw: unknown): StagedContact[] {
  if (!Array.isArray(raw)) return [];
  return raw.filter((item): item is StagedContact => {
    const r = item as Partial<StagedContact>;
    return typeof r.id === "string" && typeof r.name === "string";
  });
}

function compareStagedContacts(a: StagedContact, b: StagedContact): number {
  const ra = STAGING_STATUS_RANK[a.status];
  const rb = STAGING_STATUS_RANK[b.status];
  if (ra !== rb) return ra - rb;
  if (a.status === "enriched" && b.status === "enriched") {
    const ta = a.enriched_at ? Date.parse(a.enriched_at) : 0;
    const tb = b.enriched_at ? Date.parse(b.enriched_at) : 0;
    return tb - ta;
  }
  return Date.parse(b.created_at) - Date.parse(a.created_at);
}

/** Green glow when a contact id newly appears in the staging `recent` feed (see `loadStaging`). */
const STAGING_RECENT_HIGHLIGHT_BG = "bg-[var(--good-bg)] transition-all duration-1000";

function initials(name: string) {
  return (
    name
      .replace(/[^\p{L} ]/gu, "")
      .split(/\s+/)
      .filter(Boolean)
      .slice(0, 2)
      .map((w) => w[0])
      .join("")
      .toUpperCase() || "·"
  );
}

type NetworkRole = "INTERMEDIARY" | "STARTUP" | "INVESTOR";
const BASE: Record<NetworkRole, string> = { INTERMEDIARY: "/connector", STARTUP: "/startup", INVESTOR: "/investor" };

/** The one type each role keeps; connectors keep both. */
const ONLY: Record<NetworkRole, "investor" | "founder" | null> = { INTERMEDIARY: null, STARTUP: "investor", INVESTOR: "founder" };

const TYPE_LABEL: Record<TypeCheck, string> = {
  investor: "Investor",
  founder: "Founder",
  both: "Founder and investor",
  neither: "Neither",
  unclear: "Unclear",
};

/** Same rule as the backend's contact_type::fits. */
const fits = (only: string, check: TypeCheck | null, confirmed = false) => confirmed || !check || check === only || check === "both";

type NetworkLimits = {
  plan: string;
  contacts: number;
  contact_limit: number;
  enrichments_left: number;
  enrichments_monthly: number;
};

/** A button that opens a short list of actions. */
function Menu({ label, className, items }: { label: string; className: string; items: { label: string; onClick: () => void }[] }) {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const close = (e: Event) => {
      if (e instanceof KeyboardEvent ? e.key === "Escape" : !ref.current?.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener("pointerdown", close);
    document.addEventListener("keydown", close);
    return () => {
      document.removeEventListener("pointerdown", close);
      document.removeEventListener("keydown", close);
    };
  }, [open]);
  return (
    <div ref={ref} className="relative">
      <button type="button" aria-expanded={open} onClick={() => setOpen((v) => !v)} className={className}>
        {label}
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
          <path d="M6 9l6 6l6 -6" />
        </svg>
      </button>
      {open && (
        <div className="absolute right-0 top-full z-20 mt-1.5 flex min-w-48 flex-col rounded-[10px] border border-[var(--border)] bg-[var(--bg-card)] p-1 shadow-[var(--card-shadow)]">
          {items.map((item) => (
            <button
              key={item.label}
              type="button"
              onClick={() => {
                setOpen(false);
                item.onClick();
              }}
              className="min-h-10 rounded-[8px] px-3 text-left text-[13px] font-medium hover:bg-[var(--overlay-4)]"
            >
              {item.label}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

function MyNetworkInner({ role }: { role: NetworkRole }) {
  const searchParams = useSearchParams();
  const router = useRouter();
  const { token, loading } = useAuth(role);
  const base = BASE[role];
  const isConnector = role === "INTERMEDIARY";
  const only = ONLY[role];
  const title = only === "investor" ? "My Investors" : only === "founder" ? "My Founders" : "My Network";
  const people = only ? `${only}s` : "investors and founders";
  const [limits, setLimits] = useState<NetworkLimits | null>(null);
  const [isSuperAdmin, setIsSuperAdmin] = useState(false);
  const [actingAsUserId, setActingAsUserId] = useState("");
  const [actingOptions, setActingOptions] = useState<AdminUserOption[]>([]);
  const [contacts, setContacts] = useState<Contact[]>([]);
  const [tab, setTab] = useState<"all" | "investor" | "founder">("all");
  const [query, setQuery] = useState("");
  const [notice, setNotice] = useState<string | null>(null);
  const [view, setView] = useState<"contacts" | "review" | null>(null);
  const [starting, setStarting] = useState(false);
  const [networkLoaded, setNetworkLoaded] = useState(false);
  const [stagingLoaded, setStagingLoaded] = useState(false);
  const loaded = networkLoaded && stagingLoaded;
  const [adding, setAdding] = useState(false);
  const [showForm, setShowForm] = useState(false);
  const [page, setPageRaw] = useState(() => {
    const p = Number(searchParams.get("page"));
    return p > 0 ? p : 1;
  });
  const [pageSize, setPageSizeRaw] = useState(() => {
    const s = Number(searchParams.get("size"));
    return [5, 10, 25, 50].includes(s) ? s : 10;
  });
  const setPage = setPageRaw;
  const prevPageSize = useRef(pageSize);
  const [contactModalMode, setContactModalMode] = useState<"view" | "edit" | "reach">("view");
  const [reach, setReach] = useState<ReachOuts | null>(null);
  // A link from Kevin that opens one contact's draft.
  const [reachLink, setReachLink] = useState(() => searchParams.get("reach"));
  const [editForm, setEditForm] = useState({
    name: "",
    email: "",
    firm_or_company: "",
    linkedin_url: "",
    website: "",
    sector_focus: "",
    stage_focus: "",
    ticket_size: "",
    geography: "",
    one_liner: "",
    notes: "",
  });
  const [savingEdit, setSavingEdit] = useState(false);
  const [editMsg, setEditMsg] = useState<string | null>(null);
  const [viewingContact, setViewingContact] = useState<Contact | null>(null);
  const [enrichmentCredits, setEnrichmentCredits] = useState(0);

  const sheetInputRef = useRef<HTMLInputElement>(null);
  const [ipfsLoading, setIpfsLoading] = useState(false);
  const [ipfsResult, setIpfsResult] = useState<{ cid: string; url: string; count: number } | null>(null);
  const [sheetPreview, setSheetPreview] = useState<{
    investors: SheetContact[];
    founders: SheetContact[];
  } | null>(null);
  const [checkingIds, setCheckingIds] = useState<Set<string>>(() => new Set());

  const [staged, setStaged] = useState<StagedContact[]>([]);
  const [stagingTab, setStagingTab] = useState<"investor" | "founder" | "all">("all");
  const [stagingPage, setStagingPage] = useState(0);
  const [stagingTotal, setStagingTotal] = useState(0);
  const [stagingCounts, setStagingCounts] = useState({ pending: 0, enriching: 0, enriched: 0, failed: 0, held: 0 });
  const [selectedStaged, setSelectedStaged] = useState<Set<string>>(new Set());
  const [importingStaged, setImportingStaged] = useState(false);
  const [editingStagedId, setEditingStagedId] = useState<string | null>(null);
  const [editStagedForm, setEditStagedForm] = useState<Partial<StagedContact>>({});
  const [savingStagedEdit, setSavingStagedEdit] = useState(false);
  const [recentlyEnriched, setRecentlyEnriched] = useState<Set<string>>(() => new Set());
  const wasEnriching = useRef(false);
  const prevRecentFeedIdsRef = useRef<Set<string>>(new Set());

  const [form, setForm] = useState({
    role: (only ?? "investor") as "investor" | "founder",
    name: "",
    email: "",
    firm_or_company: "",
    linkedin_url: "",
    notes: "",
  });

  const connectorApiUrl = useCallback(
    (path: string) => {
      const url = new URL(`${API_BASE}${path}`);
      if (isSuperAdmin && actingAsUserId) {
        url.searchParams.set("as_user", actingAsUserId);
      }
      return url.toString();
    },
    [isSuperAdmin, actingAsUserId],
  );

  const load = useCallback(async () => {
    if (!token) return;
    const [networkRes, limitsRes] = await Promise.all([
      fetch(connectorApiUrl("/connector-profile/network"), { headers: authHeaders(token) }),
      fetch(connectorApiUrl("/connector-profile/network/limits"), { headers: authHeaders(token) }),
    ]);
    if (networkRes.ok) {
      const rows = (await networkRes.json()) as Contact[];
      setContacts(rows);
      // Keep an open contact in step, e.g. when its check has just finished.
      setViewingContact((v) => (v ? (rows.find((r) => r.id === v.id) ?? v) : v));
    }
    if (limitsRes.ok) {
      const l = (await limitsRes.json()) as NetworkLimits;
      setLimits(l);
      setEnrichmentCredits(l.enrichments_left ?? 0);
    }
    if (only && !actingAsUserId) {
      const r = await fetch(`${API_BASE}/reach-out`, { headers: authHeaders(token) }).catch(() => null);
      if (r?.ok) setReach((await r.json()) as ReachOuts);
    }
    if (networkRes.ok) setNetworkLoaded(true);
    else if (networkRes.status !== 401) setNotice("Couldn't load your contacts. Refresh the page.");
  }, [token, connectorApiUrl, only, actingAsUserId]);

  const loadStaging = useCallback(async () => {
    if (!token) return;
    try {
      const res = await fetch(
        connectorApiUrl(`/connector-profile/network/staging?page=${stagingPage}&per_page=50`),
        { headers: authHeaders(token) },
      );
      if (!res.ok) return;
      const data = await res.json();

      let next: StagedContact[];
      let total: number;
      let counts = { pending: 0, enriching: 0, enriched: 0, failed: 0, held: 0 };

      if (Array.isArray(data)) {
        next = (data as StagedContact[]).slice(stagingPage * 50, (stagingPage + 1) * 50);
        total = data.length;
        for (const c of data as { status: string }[]) {
          if (c.status in counts) counts[c.status as keyof typeof counts]++;
        }
      } else {
        next = data.contacts ?? [];
        total = data.total ?? 0;
        counts = { held: 0, ...(data.counts ?? { pending: 0, enriching: 0, enriched: 0, failed: 0 }) };
      }

      const recentRaw = Array.isArray(data) ? [] : ((data as { recent?: unknown }).recent ?? []);
      const recentList = parseRecentStagingFromApi(recentRaw);

      const prevFeedIds = prevRecentFeedIdsRef.current;
      const seedRecentFeed = prevFeedIds.size === 0 && recentList.length > 0;
      const newlyInRecentFeed = seedRecentFeed
        ? []
        : recentList.filter((r) => !prevFeedIds.has(r.id)).map((r) => r.id);
      if (newlyInRecentFeed.length > 0) {
        setRecentlyEnriched((prevSet) => {
          const n = new Set(prevSet);
          for (const id of newlyInRecentFeed) n.add(id);
          return n;
        });
        for (const id of newlyInRecentFeed) {
          window.setTimeout(() => {
            setRecentlyEnriched((prevSet) => {
              const n = new Set(prevSet);
              n.delete(id);
              return n;
            });
          }, 3000);
        }
      }
      prevRecentFeedIdsRef.current = new Set(recentList.map((r) => r.id));

      setStaged(next);
      setStagingTotal(total);
      setStagingCounts(counts);
    } finally {
      setStagingLoaded(true);
    }
  }, [token, stagingPage, connectorApiUrl]);

  useEffect(() => {
    load();
  }, [load]);
  useEffect(() => {
    if (token) loadStaging();
  }, [token, loadStaging]);

  useEffect(() => {
    if (stagingTotal <= 0) return;
    const maxPage = Math.max(0, Math.ceil(stagingTotal / 50) - 1);
    if (stagingPage > maxPage) setStagingPage(maxPage);
  }, [stagingTotal, stagingPage]);

  useEffect(() => {
    if (stagingCounts.enriching > 0) {
      wasEnriching.current = true;
      const timer = setInterval(() => loadStaging(), 2000);
      return () => clearInterval(timer);
    }
    if (wasEnriching.current) {
      // Just finished: refresh enrichments left and clear old messages.
      wasEnriching.current = false;
      setNotice(null);
      void load();
    }
  }, [stagingCounts, loadStaging, load]);

  useEffect(() => {
    if (!token) return;
    let cancelled = false;
    const run = async () => {
      const meRes = await fetch(`${API_BASE}/auth/me`, { headers: authHeaders(token) });
      if (!meRes.ok) return;
      const me = (await meRes.json()) as { is_super_admin?: boolean };
      if (cancelled) return;
      const superAdmin = Boolean(me.is_super_admin);
      setIsSuperAdmin(superAdmin);
      if (!superAdmin) {
        setActingOptions([]);
        setActingAsUserId("");
        return;
      }
      const usersRes = await fetch(`${API_BASE}/admin/users`, { headers: authHeaders(token) });
      if (!usersRes.ok || cancelled) return;
      const users = (await usersRes.json()) as AdminUserOption[];
      const intermediaries = users.filter((u) => u.role === role);
      setActingOptions(intermediaries);
      setActingAsUserId((prev) => prev || intermediaries[0]?.id || "");
    };
    void run();
    return () => {
      cancelled = true;
    };
  }, [token, role]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    return contacts.filter(
      (c) =>
        (tab === "all" || c.role === tab) &&
        (!q ||
          [c.name, c.firm_or_company, c.email, c.sector_focus, c.stage_focus, c.geography]
            .filter(Boolean)
            .join(" ")
            .toLowerCase()
            .includes(q)),
    );
  }, [contacts, tab, query]);
  const totalPages = Math.max(1, Math.ceil(filtered.length / pageSize));
  const paginated = filtered.slice((page - 1) * pageSize, page * pageSize);

  useEffect(() => {
    setPage(1);
  }, [tab, query]);

  useEffect(() => {
    setPageRaw((prev) => {
      const firstItem = (prev - 1) * prevPageSize.current + 1;
      return Math.max(1, Math.ceil(firstItem / pageSize));
    });
  }, [pageSize]);

  useEffect(() => {
    prevPageSize.current = pageSize;
  }, [pageSize]);

  useEffect(() => {
    const params = new URLSearchParams(searchParams.toString());
    params.delete("reach");
    params.set("page", String(page));
    params.set("size", String(pageSize));
    router.replace(`?${params.toString()}`, { scroll: false });
  }, [page, pageSize]);

  const filteredStaged = useMemo(() => {
    const filtered = stagingTab === "all" ? staged : staged.filter((s) => s.role === stagingTab);
    return [...filtered].sort(compareStagedContacts);
  }, [staged, stagingTab]);

  const investorCount = contacts.filter((c) => c.role === "investor").length;
  const founderCount = contacts.filter((c) => c.role === "founder").length;
  const stagedInvestorCount = staged.filter((s) => s.role === "investor").length;
  const stagedFounderCount = staged.filter((s) => s.role === "founder").length;
  const stagedHeldCount = stagingCounts.held;
  // Ready to import: enriched, and not held back by the type check.
  const stagedEnrichedCount = stagingCounts.enriched - stagedHeldCount;
  const selectedRows = staged.filter((s) => selectedStaged.has(s.id));
  const selectedCheckable = selectedRows.filter((s) => s.status === "pending" || s.status === "failed").length;
  const selectedReady = selectedRows.filter((s) => s.status === "enriched" && (!only || fits(only, s.type_check))).length;
  const stagedPendingCount = stagingCounts.pending;
  const stagedFailedCount = stagingCounts.failed;
  const plan = limits?.plan ?? "free";
  const isFreeTier = plan === "free";
  const contactCount = contacts.length;
  const contactLimit = limits?.contact_limit ?? 50;
  const atLimit = contactCount >= contactLimit;

  async function onAdd(e: FormEvent) {
    e.preventDefault();
    if (!token) return;
    setAdding(true);
    const res = await fetch(connectorApiUrl("/connector-profile/network"), {
      method: "POST",
      headers: authJsonHeaders(token),
      body: JSON.stringify(form),
    });
    if (res.ok) {
      const added = (await res.json()) as Contact;
      setNotice("Contact added.");
      if (only) void onCheckContact(added.id);
      setForm({ role: only ?? "investor", name: "", email: "", firm_or_company: "", linkedin_url: "", notes: "" });
      setShowForm(false);
      load();
    } else {
      setNotice("Error adding contact.");
    }
    setAdding(false);
    setTimeout(() => setNotice(null), 3000);
  }

  /** Kevin looks the contact up: right type? Uses one enrichment. */
  async function onCheckContact(id: string) {
    if (!token || checkingIds.has(id)) return;
    setCheckingIds((prev) => new Set(prev).add(id));
    try {
      const res = await fetch(connectorApiUrl(`/connector-profile/network/${id}/check`), { method: "POST", headers: authHeaders(token) });
      if (res.ok) {
        const c = (await res.json()) as Contact;
        setViewingContact((v) => (v?.id === id ? c : v));
      } else {
        setNotice(res.status === 402 ? "No enrichments left this month." : "Kevin couldn't check this contact.");
        setTimeout(() => setNotice(null), 4000);
      }
    } catch {
      setNotice("Kevin couldn't check this contact.");
      setTimeout(() => setNotice(null), 4000);
    }
    setCheckingIds((prev) => {
      const next = new Set(prev);
      next.delete(id);
      return next;
    });
    await load();
  }

  async function onConfirmContactType(id: string) {
    if (!token) return;
    const res = await fetch(connectorApiUrl(`/connector-profile/network/${id}/confirm-type`), { method: "POST", headers: authHeaders(token) });
    if (res.ok) {
      const c = (await res.json()) as Contact;
      setViewingContact((v) => (v?.id === id ? c : v));
    }
    load();
  }

  async function onDelete(id: string) {
    if (!token || !confirm("Delete this contact?")) return;
    await fetch(connectorApiUrl(`/connector-profile/network/${id}`), {
      method: "DELETE",
      headers: authHeaders(token),
    });
    setViewingContact((v) => (v?.id === id ? null : v));
    setContactModalMode("view");
    load();
  }

  async function onArchive(id: string) {
    if (!token) return;
    await fetch(connectorApiUrl(`/connector-profile/network/${id}/archive`), {
      method: "POST",
      headers: authHeaders(token),
    });
    setViewingContact((v) => (v?.id === id ? null : v));
    setContactModalMode("view");
    load();
  }

  function populateEditFormFromContact(c: Contact) {
    setEditForm({
      name: c.name,
      email: c.email ?? "",
      firm_or_company: c.firm_or_company ?? "",
      linkedin_url: c.linkedin_url ?? "",
      website: c.website ?? "",
      sector_focus: c.sector_focus ?? "",
      stage_focus: c.stage_focus ?? "",
      ticket_size: c.ticket_size ?? "",
      geography: c.geography ?? "",
      one_liner: c.one_liner ?? "",
      notes: c.notes ?? "",
    });
  }

  function openContactModalView(c: Contact) {
    setViewingContact(c);
    setContactModalMode("view");
    setEditMsg(null);
  }

  function openContactModalEdit(c: Contact) {
    setViewingContact(c);
    setContactModalMode("edit");
    populateEditFormFromContact(c);
    setEditMsg(null);
  }

  const closeContactModal = useCallback(() => {
    setViewingContact(null);
    setContactModalMode("view");
    setEditMsg(null);
  }, []);

  function cancelContactModalEdit() {
    if (!viewingContact) return;
    setContactModalMode("view");
    populateEditFormFromContact(viewingContact);
    setEditMsg(null);
  }

  async function onSaveContactModal() {
    if (!token || !viewingContact) return;
    setSavingEdit(true);
    setEditMsg(null);
    console.log("PUT URL:", connectorApiUrl(`/connector-profile/network/${viewingContact.id}`));
    const res = await fetch(connectorApiUrl(`/connector-profile/network/${viewingContact.id}`), {
      method: "PUT",
      headers: authJsonHeaders(token),
      body: JSON.stringify({ role: viewingContact.role, ...editForm }),
    });
    if (res.ok) {
      closeContactModal();
      await load();
    } else {
      setEditMsg("Save failed.");
    }
    setSavingEdit(false);
  }

  useEffect(() => {
    if (!viewingContact) return;
    document.body.style.overflow = "hidden";
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") closeContactModal();
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
      document.body.style.overflow = "";
    };
  }, [viewingContact, closeContactModal]);

  useEffect(() => {
    if (!reachLink || !networkLoaded || !reach) return;
    const c = contacts.find((x) => x.id === reachLink);
    setReachLink(null);
    if (!c) return setNotice("That contact isn't in your list any more.");
    setViewingContact(c);
    setEditMsg(null);
    setContactModalMode(reach.sent.some((s) => s.contact_id === c.id) ? "view" : "reach");
  }, [reachLink, networkLoaded, reach, contacts]);

  async function onSaveContactEmail(c: Contact, email: string) {
    if (!token) return false;
    const { role, name, firm_or_company, linkedin_url, website, sector_focus, stage_focus, ticket_size, geography, one_liner, notes } = c;
    const res = await fetch(connectorApiUrl(`/connector-profile/network/${c.id}`), {
      method: "PUT",
      headers: authJsonHeaders(token),
      body: JSON.stringify({ role, name, email, firm_or_company, linkedin_url, website, sector_focus, stage_focus, ticket_size, geography, one_liner, notes }),
    }).catch(() => null);
    if (res?.ok) await load();
    return Boolean(res?.ok);
  }

  function onSheetFile(e: ChangeEvent<HTMLInputElement>) {
    const file = e.target.files?.[0];
    if (!file) return;
    setNotice(null);
    const reader = new FileReader();
    reader.onload = (ev) => {
      try {
        const data = new Uint8Array(ev.target!.result as ArrayBuffer);
        const workbook = XLSX.read(data, { type: "array" });
        const sheets = workbook.SheetNames.map((n) => {
          const ws = workbook.Sheets[n];
          const rows = XLSX.utils.sheet_to_json<unknown[]>(ws, { header: 1, defval: "", blankrows: true });
          const start = XLSX.utils.decode_range(ws["!ref"] ?? "A1").s;
          const links = rows.map((row, r) =>
            Array.from(row, (_, c) => {
              const at = ws[XLSX.utils.encode_cell({ r: r + start.r, c: c + start.c })] as XLSX.CellObject | undefined;
              return at?.l?.Target ?? "";
            }),
          );
          return { rows, links };
        });
        const { contacts: found, skipped } = readSheets(sheets, only);
        if (found.length === 0) {
          setSheetPreview(null);
          setNotice(
            skipped > 0
              ? `No ${people} found: all ${skipped} rows are marked as ${only === "investor" ? "founders" : "investors"}.`
              : "No contacts found. Check that your spreadsheet has name, email, or firm columns.",
          );
          return;
        }
        const investors = found.filter((c) => c.role === "investor");
        const founders = found.filter((c) => c.role === "founder");
        if (investors.length > 0 && founders.length > 0) setSheetPreview({ investors, founders });
        else void onStageContacts(found, skipped);
      } catch (err) {
        console.error("Sheet parse error:", err);
        setNotice("Couldn't read that file. Save it as CSV and try again.");
      }
    };
    reader.readAsArrayBuffer(file);
    e.target.value = "";
  }

  async function onStageContacts(toStage: SheetContact[], skipped = 0) {
    if (!token) return;
    setSheetPreview(null);
    setNotice("Uploading…");
    const CHUNK = 200;
    let totalStaged = 0;
    for (let i = 0; i < toStage.length; i += CHUNK) {
      const chunk = toStage.slice(i, i + CHUNK).map((r) => ({
        role: r.role,
        name: r.name,
        firm_or_company: r.firm_or_company || null,
        raw_notes: r.notes || null,
        email: r.email || null,
        linkedin_url: r.linkedin_url || null,
        website: r.website || null,
        sector_focus: r.sector_focus || null,
        stage_focus: r.stage_focus || null,
        ticket_size: r.ticket_size || null,
        geography: r.geography || null,
      }));
      const res = await fetch(connectorApiUrl("/connector-profile/network/stage"), {
        method: "POST",
        headers: authJsonHeaders(token),
        body: JSON.stringify({ contacts: chunk }),
      });
      if (res.ok) {
        const data = await res.json();
        totalStaged += data.staged ?? 0;
      }
    }
    const lost = toStage.length - totalStaged;
    setNotice(
      [lost > 0 && `${lost} couldn't be uploaded. Try them again.`, skipped > 0 && `${skipped} skipped: marked as ${only === "investor" ? "founders" : "investors"}.`]
        .filter(Boolean)
        .join(" ") || null,
    );
    setStagingPage(0);
    setView("review");
    await loadStaging();
  }

  /** The server marks contacts as enriching just after it answers. */
  function watchEnriching() {
    wasEnriching.current = true;
    setStarting(true);
    window.setTimeout(() => void loadStaging().finally(() => setStarting(false)), 800);
  }

  async function onEnrichSelected() {
    if (!token || selectedStaged.size === 0) return;
    const res = await fetch(connectorApiUrl("/connector-profile/network/staging/enrich"), {
      method: "POST",
      headers: authJsonHeaders(token),
      body: JSON.stringify({ ids: Array.from(selectedStaged) }),
    });
    if (res.ok) {
      setSelectedStaged(new Set());
      watchEnriching();
    }
  }

  async function onEnrichAll(role?: "investor" | "founder") {
    if (!token) return;
    const res = await fetch(connectorApiUrl("/connector-profile/network/staging/enrich"), {
      method: "POST",
      headers: authJsonHeaders(token),
      body: JSON.stringify({ role: role ?? null }),
    });
    if (res.ok) {
      watchEnriching();
    }
  }

  async function onImportEnriched(ids?: string[], opts: { confirm_type?: boolean; unchecked?: boolean } = {}) {
    if (!token) return;
    setImportingStaged(true);
    const res = await fetch(connectorApiUrl("/connector-profile/network/staging/import"), {
      method: "POST",
      headers: authJsonHeaders(token),
      body: JSON.stringify({ ids: ids ?? null, ...opts }),
    });
    if (res.ok) {
      const data = await res.json();
      setNotice(
        `Added ${data.imported} ${only ?? "contact"}${data.imported === 1 ? "" : "s"}.${data.over_limit > 0 ? ` ${data.over_limit} didn't fit: your plan holds ${data.contact_limit.toLocaleString()}.` : ""}`,
      );
      setSelectedStaged(new Set());
      loadStaging();
      load();
    } else {
      setNotice("That didn't work. Try again.");
    }
    setImportingStaged(false);
  }

  async function onRetryContact(id: string) {
    if (!token) return;
    await fetch(connectorApiUrl("/connector-profile/network/staging/enrich"), {
      method: "POST",
      headers: authJsonHeaders(token),
      body: JSON.stringify({ ids: [id] }),
    });
    watchEnriching();
  }

  async function onClearStaging() {
    if (!token || !confirm("Remove everyone waiting for review?")) return;
    const res = await fetch(connectorApiUrl("/connector-profile/network/staging"), {
      method: "DELETE",
      headers: authHeaders(token),
    });
    if (res.ok) {
      setStagingPage(0);
      setNotice(null);
      setSelectedStaged(new Set());
      loadStaging();
    }
  }

  async function onExportNetwork() {
    if (!token) return;
    const res = await fetch(connectorApiUrl("/connector-profile/network/export"), { headers: authHeaders(token) });
    if (!res.ok) return;
    const data: Record<string, unknown>[] = await res.json();
    if (data.length === 0) return;
    const XLSX = await import("xlsx");
    const ws = XLSX.utils.json_to_sheet(data);
    const wb = XLSX.utils.book_new();
    XLSX.utils.book_append_sheet(wb, ws, "Network");
    XLSX.writeFile(wb, `metatron-network-${new Date().toISOString().slice(0, 10)}.xlsx`);
  }

  async function onIpfsSnapshot() {
    if (!token) return;
    setIpfsLoading(true);
    const res = await fetch(connectorApiUrl("/connector-profile/network/ipfs-snapshot"), {
      method: "POST",
      headers: authHeaders(token),
    });
    if (res.ok) {
      const data = await res.json();
      setIpfsResult(data);
    }
    setIpfsLoading(false);
  }

  async function onDeleteStaged(id: string) {
    if (!token) return;
    const res = await fetch(connectorApiUrl(`/connector-profile/network/staging/${id}`), {
      method: "DELETE",
      headers: authHeaders(token),
    });
    if (res.ok) loadStaging();
  }

  function startEditStaged(s: StagedContact) {
    setEditingStagedId(s.id);
    setEditStagedForm({
      contact_name: s.contact_name ?? "",
      email: s.email ?? "",
      linkedin_url: s.linkedin_url ?? "",
      website: s.website ?? "",
      sector_focus: s.sector_focus ?? "",
      stage_focus: s.stage_focus ?? "",
      ticket_size: s.ticket_size ?? "",
      geography: s.geography ?? "",
      one_liner: s.one_liner ?? "",
    });
  }

  async function onSaveStagedEdit(id: string) {
    if (!token) return;
    setSavingStagedEdit(true);
    const res = await fetch(connectorApiUrl(`/connector-profile/network/staging/${id}`), {
      method: "PUT",
      headers: authJsonHeaders(token),
      body: JSON.stringify(editStagedForm),
    });
    if (res.ok) {
      setEditingStagedId(null);
      loadStaging();
    }
    setSavingStagedEdit(false);
  }

  if (loading) return null;

  const card = "rounded-[var(--radius)] border border-[var(--border)] bg-[var(--bg-card)] shadow-[var(--card-shadow)]";
  const btn =
    "inline-flex min-h-10 items-center justify-center gap-2 whitespace-nowrap rounded-[10px] border border-[var(--overlay-12)] px-4 text-[13px] font-medium text-[var(--text)] hover:bg-[var(--overlay-4)] disabled:opacity-50";
  const btnSm =
    "inline-flex min-h-8 items-center justify-center whitespace-nowrap rounded-[8px] border border-[var(--overlay-12)] px-3 text-xs font-medium text-[var(--text)] hover:bg-[var(--overlay-4)] disabled:opacity-50";
  const btnPrimary =
    "inline-flex min-h-10 items-center justify-center gap-2 whitespace-nowrap rounded-[10px] bg-metatron-accent px-4 text-[13px] font-semibold text-white hover:bg-metatron-accent-hover disabled:opacity-50";
  const input =
    "w-full min-h-11 rounded-[10px] border border-[var(--overlay-12)] bg-[var(--bg)] px-3.5 py-2.5 text-sm text-[var(--text)] outline-none focus:border-metatron-accent";
  const field = "flex flex-col gap-1.5 text-[13px] font-semibold";
  const seg = (on: boolean) =>
    `inline-flex min-h-9 items-center gap-1.5 rounded-[8px] px-3 text-[13px] ${
      on ? "bg-metatron-accent/15 font-semibold text-[var(--text)]" : "text-[var(--text-muted)] hover:text-[var(--text)]"
    }`;

  const statusBadge = (status: StagedContact["status"]) => {
    const map = {
      pending: "bg-[var(--overlay-6)] text-[var(--text-muted)]",
      enriching: "bg-metatron-accent/15 text-[var(--accent-fg)] animate-pulse",
      enriched: "bg-[var(--good-bg)] text-[var(--good)]",
      failed: "bg-[var(--overlay-6)] text-[var(--danger)]",
    };
    const label = { pending: "Not checked", enriching: "Checking", enriched: "Ready", failed: "Failed" };
    return <span className={`whitespace-nowrap rounded-full px-2.5 py-0.5 text-xs font-semibold ${map[status]}`}>{label[status]}</span>;
  };

  const misfit = (check: TypeCheck) =>
    check === "unclear" ? "Not sure" : check === "neither" ? `Not ${only === "investor" ? "an investor" : "a founder"}` : `Looks like ${check === "investor" ? "an investor" : "a founder"}`;
  const pill = "whitespace-nowrap rounded-full px-2.5 py-0.5 text-xs font-semibold";
  /** Founders and investors: is this contact the type they can keep? */
  const typeBadge = (check: TypeCheck | null, confirmed = false) => {
    if (!only) return null;
    if (confirmed) return <span className={`${pill} bg-[var(--good-bg)] text-[var(--good)]`}>Confirmed</span>;
    if (!check) return <span className={`${pill} bg-[var(--overlay-6)] text-[var(--text-muted)]`}>Not checked</span>;
    return (
      <span className={`${pill} ${fits(only, check) ? "bg-[var(--good-bg)] text-[var(--good)]" : "bg-[var(--overlay-6)] text-[var(--warn)]"}`}>{fits(only, check) ? TYPE_LABEL[check] : misfit(check)}</span>
    );
  };

  const reachOf = (id: string) => reach?.sent.find((s) => s.contact_id === id);
  const reachBadge = (s: ReachStatus) => (
    <span className={`${pill} ${s.status === "connected" ? "bg-[var(--good-bg)] text-[var(--good)]" : "bg-[var(--overlay-6)] text-[var(--text-muted)]"}`}>{REACH_LABEL[s.status]}</span>
  );

  const introduceHref = (c: Contact) => {
    const p = new URLSearchParams({ a_name: c.name });
    if (c.email) p.set("a_email", c.email);
    return `${base}/introductions?${p.toString()}`;
  };

  const tabCount = { all: contactCount, investor: investorCount, founder: founderCount };
  const enrichingNow = stagingCounts.enriching;
  const busy = starting || enrichingNow > 0;
  // Contacts Kevin would look up now; the rest wait for next month.
  const checkable = Math.min(stagedPendingCount + stagedFailedCount, enrichmentCredits);
  const reviewing = stagingTotal > 0 && (view === "review" || contactCount === 0 || (view === null && (busy || stagedEnrichedCount > 0)));
  const empty = contactCount === 0 && stagingTotal === 0;
  const count = (n: number, one: string) => `${n.toLocaleString()} ${one}${n === 1 ? "" : "s"}`;
  const noun = only ?? "contact";
  const pickSheet = () => sheetInputRef.current?.click();
  const typeSeg = (value: typeof tab, set: (t: typeof tab) => void, counts: Record<typeof tab, number>) => (
    <div role="group" aria-label="Show" className="flex gap-1 self-start rounded-[10px] border border-[var(--border)] bg-[var(--bg-card)] p-1">
      {(["all", "investor", "founder"] as const).map((t) => (
        <button key={t} type="button" aria-pressed={value === t} onClick={() => set(t)} className={seg(value === t)}>
          {t === "all" ? "All" : t === "investor" ? "Investors" : "Founders"}
          <span className="text-xs text-[var(--text-muted)]">{counts[t]}</span>
        </button>
      ))}
    </div>
  );

  return (
    <main className="min-w-0 flex-1 text-[var(--text)]">
      <div className="mx-auto flex max-w-5xl flex-col gap-5 p-6 md:p-10">
        <header className="flex flex-wrap items-center justify-between gap-4">
          <div className="flex flex-col gap-1.5">
            <h1 className="text-[28px] font-semibold tracking-tight">{title}</h1>
            {contactCount > 0 && (
              <p className="flex gap-3 text-sm text-[var(--text-muted)]">
                <span className={atLimit ? "text-[var(--danger)]" : ""}>
                  {contactCount.toLocaleString()} of {contactLimit.toLocaleString()} contacts
                </span>
                {atLimit && plan !== "pro" && (
                  <UpgradeButton className="font-medium text-[var(--accent-fg)] hover:underline">Upgrade</UpgradeButton>
                )}
              </p>
            )}
            {isSuperAdmin && (
              <label className="mt-2 flex items-center gap-2 text-xs text-[var(--text-muted)]">
                Acting as
                <select
                  value={actingAsUserId}
                  onChange={(e) => setActingAsUserId(e.target.value)}
                  className="min-h-8 rounded-[8px] border border-[var(--overlay-12)] bg-[var(--bg)] px-2 text-xs text-[var(--text)]"
                >
                  {actingOptions.length === 0 ? (
                    <option value="">No intermediary users</option>
                  ) : (
                    actingOptions.map((u) => (
                      <option key={u.id} value={u.id}>
                        {u.email}
                      </option>
                    ))
                  )}
                </select>
              </label>
            )}
          </div>
          <input ref={sheetInputRef} type="file" accept=".xlsx,.xls,.csv" className="hidden" onChange={onSheetFile} />
          {loaded && !empty && (
            <div className="flex gap-2">
              {contactCount > 0 && (
                <Menu
                  label="More"
                  className={btn}
                  items={[
                    { label: "Export to Excel", onClick: () => void onExportNetwork() },
                    ...(isConnector && !isFreeTier ? [{ label: ipfsLoading ? "Anchoring…" : "Anchor to IPFS", onClick: () => void onIpfsSnapshot() }] : []),
                  ]}
                />
              )}
              <Menu
                label="Add"
                className={reviewing ? btn : btnPrimary}
                items={[
                  { label: "Upload spreadsheet", onClick: pickSheet },
                  { label: "Add one person", onClick: () => setShowForm(true) },
                ]}
              />
            </div>
          )}
        </header>

        {notice && (
          <p role="status" className="text-sm text-[var(--accent-fg)]">
            {notice}
          </p>
        )}
        {ipfsResult?.cid && (
          <a href={ipfsResult.url} target="_blank" rel="noopener noreferrer" className="font-mono text-xs text-[var(--accent-fg)] hover:underline">
            {ipfsResult.cid.slice(0, 16)}… ({ipfsResult.count} contacts)
          </a>
        )}

        {showForm && (
          <form onSubmit={onAdd} className={`${card} flex flex-col gap-4 border-metatron-accent/40 p-5`}>
            <h2 className="text-base font-semibold">{only ? `Add ${only === "investor" ? "an investor" : "a founder"}` : "Add a contact"}</h2>
            <div className="grid gap-4 sm:grid-cols-2">
              {!only && (
                <label className={field}>
                  <span>Type</span>
                  <select
                    value={form.role}
                    onChange={(e) => setForm((f) => ({ ...f, role: e.target.value as "investor" | "founder" }))}
                    className={input}
                  >
                    <option value="investor">Investor</option>
                    <option value="founder">Founder</option>
                  </select>
                </label>
              )}
              <label className={field}>
                <span>Name *</span>
                <input required value={form.name} onChange={(e) => setForm((f) => ({ ...f, name: e.target.value }))} className={input} placeholder="Full name" />
              </label>
              <label className={field}>
                <span>Email</span>
                <input type="email" value={form.email} onChange={(e) => setForm((f) => ({ ...f, email: e.target.value }))} className={input} placeholder="name@example.com" />
              </label>
              <label className={field}>
                <span>Firm or company</span>
                <input value={form.firm_or_company} onChange={(e) => setForm((f) => ({ ...f, firm_or_company: e.target.value }))} className={input} />
              </label>
              <label className={field}>
                <span>LinkedIn</span>
                <input value={form.linkedin_url} onChange={(e) => setForm((f) => ({ ...f, linkedin_url: e.target.value }))} className={input} placeholder="https://linkedin.com/in/…" />
              </label>
              <label className={field}>
                <span>Notes</span>
                <input value={form.notes} onChange={(e) => setForm((f) => ({ ...f, notes: e.target.value }))} className={input} placeholder={only ? "Anything useful about them" : "Where you met, what they're looking for"} />
              </label>
            </div>
            <div className="flex justify-end gap-2">
              <button type="button" onClick={() => setShowForm(false)} className={btn}>
                Cancel
              </button>
              <button type="submit" disabled={adding} className={btnPrimary}>
                {adding ? "Adding…" : "Add contact"}
              </button>
            </div>
          </form>
        )}

        {!loaded && !notice && <MetatronLoader compact />}

        {sheetPreview && (
          <section className={`${card} flex flex-wrap items-center gap-2 p-5`}>
            <p className="min-w-0 flex-1 basis-60 text-sm">
              {count(sheetPreview.investors.length, "investor")} and {count(sheetPreview.founders.length, "founder")} found
            </p>
            <button type="button" onClick={() => void onStageContacts([...sheetPreview.investors, ...sheetPreview.founders])} className={btnPrimary}>
              Use all
            </button>
            <button type="button" onClick={() => void onStageContacts(sheetPreview.investors)} className={btn}>
              Investors only
            </button>
            <button type="button" onClick={() => void onStageContacts(sheetPreview.founders)} className={btn}>
              Founders only
            </button>
            <button type="button" onClick={() => setSheetPreview(null)} className={btn}>
              Cancel
            </button>
          </section>
        )}

        {loaded && empty && !showForm && !sheetPreview && (
          <section className="flex flex-col items-center gap-4 rounded-[var(--radius)] border border-dashed border-[var(--overlay-12)] px-6 py-14 text-center">
            <div className="flex flex-col gap-1">
              <h2 className="text-xl font-semibold">{only ? `Add the ${people} you want to reach` : "Add investors and founders"}</h2>
              <p className="text-[13px] text-[var(--text-muted)]">Excel or CSV</p>
            </div>
            <button type="button" onClick={pickSheet} className={btnPrimary}>
              Upload spreadsheet
            </button>
            <button type="button" onClick={() => setShowForm(true)} className="min-h-8 text-[13px] font-medium text-[var(--accent-fg)] hover:underline">
              Add one person
            </button>
          </section>
        )}

        {loaded && contactCount > 0 && stagingTotal > 0 && (
          <div role="group" aria-label="View" className="flex gap-6 border-b border-[var(--border)] text-sm">
            {(
              [
                [false, "Contacts", contactCount],
                [true, "To review", stagingTotal],
              ] as const
            ).map(([on, label, n]) => (
              <button
                key={label}
                type="button"
                aria-pressed={reviewing === on}
                onClick={() => setView(on ? "review" : "contacts")}
                className={`-mb-px min-h-10 border-b-2 ${reviewing === on ? "border-metatron-accent font-semibold text-[var(--text)]" : "border-transparent text-[var(--text-muted)] hover:text-[var(--text)]"}`}
              >
                {label} <span className="text-xs text-[var(--text-muted)]">{n.toLocaleString()}</span>
              </button>
            ))}
          </div>
        )}

        {loaded && !reviewing && contactCount > 0 && (
          <>
            <div className="flex flex-wrap items-center gap-3">
              <label className="flex min-h-11 min-w-0 flex-1 basis-64 items-center gap-2 rounded-xl border border-[var(--overlay-12)] bg-[var(--bg-card)] px-3.5 text-[var(--text-muted)]">
                <span className="sr-only">Search contacts</span>
                <input
                  type="search"
                  value={query}
                  onChange={(e) => setQuery(e.target.value)}
                  placeholder="Search name, firm, sector or country"
                  className="min-w-0 flex-1 bg-transparent text-sm text-[var(--text)] outline-none"
                />
              </label>
              {!only && typeSeg(tab, setTab, tabCount)}
            </div>

            <section className={`${card} flex flex-col px-5 py-1`}>
              {paginated.length === 0 ? (
                <div className="flex flex-col items-start gap-3 py-6">
                  <p className="text-sm text-[var(--text-muted)]">No contacts match.</p>
                </div>
              ) : (
                paginated.map((c) => {
                  const focus = [c.sector_focus, c.stage_focus, c.geography].filter(Boolean).join(" · ");
                  return (
                    <div key={c.id} className="flex flex-wrap items-center gap-x-4 gap-y-2 border-t border-[var(--border)] py-3 first:border-t-0">
                      <button
                        type="button"
                        onClick={() => openContactModalView(c)}
                        className="flex min-w-0 flex-1 basis-60 items-center gap-3 rounded-[10px] text-left"
                      >
                        <span aria-hidden className="flex h-10 w-10 shrink-0 items-center justify-center rounded-full bg-[var(--overlay-6)] text-[13px] font-semibold text-[var(--text-muted)]">
                          {initials(c.name)}
                        </span>
                        <span className="flex min-w-0 flex-col">
                          <strong className="truncate text-sm hover:underline">{c.name}</strong>
                          <span className="truncate text-[13px] text-[var(--text-muted)]">
                            {[c.firm_or_company !== c.name ? c.firm_or_company : null, c.role === "investor" ? "Investor" : "Founder"].filter(Boolean).join(" · ")}
                          </span>
                        </span>
                      </button>
                      <span className="hidden min-w-0 flex-1 basis-48 truncate text-[13px] text-[var(--text-muted)] md:block">{focus}</span>
                      {checkingIds.has(c.id) ? (
                        <span className={`${pill} animate-pulse bg-metatron-accent/15 text-[var(--accent-fg)]`}>Checking</span>
                      ) : (
                        // Only when something needs attention.
                        only && !c.type_confirmed && (!c.type_check || !fits(only, c.type_check)) && typeBadge(c.type_check)
                      )}
                      {reachOf(c.id) && reachBadge(reachOf(c.id)!)}
                      {c.joined_user_id && (
                        <span className="rounded-full bg-[var(--good-bg)] px-2.5 py-0.5 text-xs font-semibold text-[var(--good)]">On metatron</span>
                      )}
                      {isConnector && (
                        <a href={introduceHref(c)} className={btnSm}>
                          Introduce
                        </a>
                      )}
                    </div>
                  );
                })
              )}
            </section>

            {filtered.length > 0 && (
              <div className="flex flex-wrap items-center justify-between gap-3 text-[13px] text-[var(--text-muted)]">
                <span>
                  Showing {(page - 1) * pageSize + 1}–{Math.min(page * pageSize, filtered.length)} of {filtered.length}
                </span>
                <div className="flex items-center gap-2">
                  <label className="sr-only" htmlFor="network-page-size">
                    Contacts per page
                  </label>
                  <select
                    id="network-page-size"
                    value={pageSize}
                    onChange={(e) => setPageSizeRaw(Number(e.target.value))}
                    className="min-h-8 rounded-[8px] border border-[var(--overlay-12)] bg-[var(--bg)] px-2 text-xs text-[var(--text)]"
                  >
                    {[10, 25, 50, 100].map((n) => (
                      <option key={n} value={n}>
                        {n} per page
                      </option>
                    ))}
                  </select>
                  {totalPages > 1 && (
                    <>
                      <button type="button" onClick={() => setPage((p) => Math.max(1, p - 1))} disabled={page === 1} className={btnSm}>
                        Previous
                      </button>
                      <button type="button" onClick={() => setPage((p) => Math.min(totalPages, p + 1))} disabled={page === totalPages} className={btnSm}>
                        Next
                      </button>
                    </>
                  )}
                </div>
              </div>
            )}
          </>
        )}

        {loaded && reviewing && (
          <>
            {busy ? (
              <section className="flex flex-col gap-2.5">
                <p className="flex flex-wrap justify-between gap-x-4 text-sm">
                  <strong>{enrichingNow > 0 ? `Kevin is checking ${count(enrichingNow, "contact")}` : "Starting…"}</strong>
                  <span className="text-[var(--text-muted)]">You can leave this page</span>
                </p>
                <div className="h-1.5 overflow-hidden rounded-full bg-[var(--overlay-8)]">
                  <div
                    className="h-full rounded-full bg-metatron-accent transition-all duration-500"
                    style={{ width: `${(stagingCounts.enriched / Math.max(1, stagingCounts.enriched + enrichingNow)) * 100}%` }}
                  />
                </div>
              </section>
            ) : (
              <section className="flex flex-wrap items-center justify-between gap-3">
                <p className="text-sm text-[var(--text-muted)]">
                  {selectedStaged.size > 0
                    ? `${selectedStaged.size} selected`
                    : [
                        stagedEnrichedCount > 0 && `${stagedEnrichedCount.toLocaleString()} ready`,
                        stagedHeldCount > 0 && `${stagedHeldCount.toLocaleString()} to look at`,
                        stagedPendingCount > 0 && `${stagedPendingCount.toLocaleString()} not checked`,
                        stagedFailedCount > 0 && `${stagedFailedCount.toLocaleString()} failed`,
                      ]
                        .filter(Boolean)
                        .join(" · ")}
                  {stagedPendingCount + stagedFailedCount > 0 && (
                    <span className={enrichmentCredits > 0 ? "" : "text-[var(--danger)]"}> · {count(enrichmentCredits, "enrichment")} left</span>
                  )}
                  {stagedPendingCount > 0 && enrichmentCredits === 0 && plan !== "pro" && !atLimit && (
                    <>
                      {" "}
                      <UpgradeButton className="font-medium text-[var(--accent-fg)] hover:underline">Upgrade</UpgradeButton>
                    </>
                  )}
                </p>
                <div className="flex flex-wrap gap-2">
                  {selectedStaged.size > 0 ? (
                    <>
                      {selectedCheckable > 0 && enrichmentCredits > 0 && (
                        <button type="button" onClick={() => void onEnrichSelected()} className={btnPrimary}>
                          Check {Math.min(selectedCheckable, enrichmentCredits)}
                        </button>
                      )}
                      {selectedReady > 0 && (
                        <button
                          type="button"
                          onClick={() => void onImportEnriched(Array.from(selectedStaged))}
                          disabled={importingStaged}
                          className={selectedCheckable > 0 && enrichmentCredits > 0 ? btn : btnPrimary}
                        >
                          {importingStaged ? "Adding…" : `Add ${selectedReady}`}
                        </button>
                      )}
                      <button type="button" onClick={() => setSelectedStaged(new Set())} className={btn}>
                        Cancel
                      </button>
                    </>
                  ) : (
                    <>
                      <button type="button" onClick={() => void onClearStaging()} className="min-h-10 px-2 text-[13px] text-[var(--text-muted)] hover:text-[var(--danger)]">
                        Clear all
                      </button>
                      {only && stagedPendingCount > 0 && enrichmentCredits === 0 && !atLimit && (
                        <button type="button" onClick={() => void onImportEnriched(undefined, { unchecked: true })} disabled={importingStaged} className={btn}>
                          Add without checking
                        </button>
                      )}
                      {checkable > 0 && (
                        <button type="button" onClick={() => void onEnrichAll()} className={stagedEnrichedCount > 0 ? btn : btnPrimary}>
                          Check {count(checkable, "contact")}
                        </button>
                      )}
                      {stagedEnrichedCount > 0 && (
                        <button type="button" onClick={() => void onImportEnriched()} disabled={importingStaged} className={btnPrimary}>
                          {importingStaged ? "Adding…" : `Add ${count(stagedEnrichedCount, noun)}`}
                        </button>
                      )}
                    </>
                  )}
                </div>
              </section>
            )}

            {!only && typeSeg(stagingTab, setStagingTab, { all: staged.length, investor: stagedInvestorCount, founder: stagedFounderCount })}

            <section className={`${card} flex flex-col px-5 py-1`}>
              <label className="flex items-center gap-3 py-2.5 text-[13px] text-[var(--text-muted)]">
                <input
                  type="checkbox"
                  checked={selectedStaged.size === filteredStaged.length && filteredStaged.length > 0}
                  onChange={(e) => setSelectedStaged(e.target.checked ? new Set(filteredStaged.map((s) => s.id)) : new Set())}
                />
                Select all{stagingTotal > 50 ? " on this page" : ""}
              </label>
              {filteredStaged.map((s) => {
                const held = s.status === "enriched" && only !== null && !fits(only, s.type_check);
                const link = s.linkedin_url || s.website;
                const focus = [s.sector_focus, s.stage_focus, s.ticket_size, s.geography].filter(Boolean).join(" · ");
                return (
                  <div key={s.id} className={`-mx-5 flex flex-col border-t border-[var(--border)] px-5 py-3 ${recentlyEnriched.has(s.id) ? STAGING_RECENT_HIGHLIGHT_BG : ""}`}>
                    <div className="flex flex-wrap items-center gap-x-4 gap-y-2 lg:grid lg:grid-cols-[minmax(0,1fr)_minmax(0,1fr)_150px_185px]">
                      <div className="flex min-w-0 basis-full items-center gap-3">
                        <input
                          type="checkbox"
                          aria-label={`Select ${s.name}`}
                          checked={selectedStaged.has(s.id)}
                          onChange={(e) =>
                            setSelectedStaged((prev) => {
                              const next = new Set(prev);
                              if (e.target.checked) next.add(s.id);
                              else next.delete(s.id);
                              return next;
                            })
                          }
                        />
                        <div className="flex min-w-0 flex-col">
                          <strong className="truncate text-sm">{s.name}</strong>
                          <span className="truncate text-[13px] text-[var(--text-muted)]">
                            {[s.firm_or_company !== s.name ? s.firm_or_company : null, s.contact_name && s.contact_name.toLowerCase() !== s.name.toLowerCase() ? s.contact_name : null, s.email]
                              .filter(Boolean)
                              .join(" · ")}
                          </span>
                          {link && (
                            <a href={webHref(link)} target="_blank" rel="noreferrer" className="truncate text-xs text-[var(--accent-fg)] hover:underline">
                              {link.replace(/^https?:\/\/(www\.)?/, "")}
                            </a>
                          )}
                        </div>
                      </div>
                      <span className="line-clamp-2 min-w-0 basis-full text-[13px] text-[var(--text-muted)] empty:hidden lg:empty:block">{held ? s.type_reason : focus}</span>
                      <span>{only && s.status === "enriched" ? typeBadge(s.type_check) : statusBadge(s.status)}</span>
                      <div className="ml-auto flex gap-3 whitespace-nowrap text-[13px] font-medium">
                        {held && (
                          <button
                            type="button"
                            onClick={() => void onImportEnriched([s.id], { confirm_type: true })}
                            disabled={importingStaged}
                            className="min-h-8 text-[var(--accent-fg)] hover:underline"
                          >
                            Add anyway
                          </button>
                        )}
                        {s.status === "failed" && !busy && enrichmentCredits > 0 && (
                          <button type="button" onClick={() => void onRetryContact(s.id)} className="min-h-8 text-[var(--accent-fg)] hover:underline">
                            Retry
                          </button>
                        )}
                        <button
                          type="button"
                          onClick={() => (editingStagedId === s.id ? setEditingStagedId(null) : startEditStaged(s))}
                          aria-label={`Edit ${s.name}`}
                          className="min-h-8 text-[var(--text-muted)] hover:text-[var(--text)]"
                        >
                          Edit
                        </button>
                        <button
                          type="button"
                          onClick={() => void onDeleteStaged(s.id)}
                          aria-label={`Remove ${s.name}`}
                          className="min-h-8 text-[var(--text-muted)] hover:text-[var(--danger)]"
                        >
                          Remove
                        </button>
                      </div>
                    </div>
                    {s.enrichment_error && <p className="mt-1 text-xs text-[var(--danger)]">{s.enrichment_error}</p>}
                    {editingStagedId === s.id && (
                      <div className="mt-3 rounded-[10px] bg-[var(--overlay-3)] p-3">
                        <div className="grid gap-3 sm:grid-cols-3">
                          {(
                            [
                              ["contact_name", "Contact name"],
                              ["email", "Email"],
                              ["linkedin_url", "LinkedIn"],
                              ["website", "Website"],
                              ["sector_focus", "Sector"],
                              ["stage_focus", "Stage"],
                              ["ticket_size", "Ticket size"],
                              ["geography", "Location"],
                              ["one_liner", "One-liner"],
                            ] as [keyof typeof editStagedForm, string][]
                          ).map(([f, label]) => (
                            <label key={f} className="flex flex-col gap-1 text-xs font-semibold">
                              <span>{label}</span>
                              <input
                                value={(editStagedForm[f] as string) ?? ""}
                                onChange={(e) => setEditStagedForm((ef) => ({ ...ef, [f]: e.target.value }))}
                                className="min-h-9 rounded-[8px] border border-[var(--overlay-12)] bg-[var(--bg)] px-2.5 text-[13px] font-normal text-[var(--text)] outline-none focus:border-metatron-accent"
                              />
                            </label>
                          ))}
                        </div>
                        <div className="mt-3 flex gap-2">
                          <button type="button" onClick={() => void onSaveStagedEdit(s.id)} disabled={savingStagedEdit} className={btnPrimary}>
                            {savingStagedEdit ? "Saving…" : "Save"}
                          </button>
                          <button type="button" onClick={() => setEditingStagedId(null)} className={btn}>
                            Cancel
                          </button>
                        </div>
                      </div>
                    )}
                  </div>
                );
              })}
            </section>

            {stagingTotal > 50 && (
              <div className="flex flex-wrap items-center justify-between gap-2 text-[13px] text-[var(--text-muted)]">
                <span>
                  Showing {stagingPage * 50 + 1}–{Math.min((stagingPage + 1) * 50, stagingTotal)} of {stagingTotal}
                </span>
                <div className="flex gap-2">
                  <button type="button" onClick={() => setStagingPage((p) => Math.max(0, p - 1))} disabled={stagingPage === 0} className={btnSm}>
                    Previous
                  </button>
                  <button
                    type="button"
                    onClick={() => setStagingPage((p) => Math.min(Math.ceil(stagingTotal / 50) - 1, p + 1))}
                    disabled={stagingPage >= Math.ceil(stagingTotal / 50) - 1}
                    className={btnSm}
                  >
                    Next
                  </button>
                </div>
              </div>
            )}
          </>
        )}

        {viewingContact && (
          <div className="fixed inset-0 z-50 flex items-center justify-center overflow-y-auto px-4 py-8">
            <div className="absolute inset-0 bg-black/60" aria-hidden onClick={closeContactModal} />
            <div
              role="dialog"
              aria-modal="true"
              aria-labelledby="contact-modal-title"
              className="relative z-10 flex max-h-[min(90vh,800px)] w-full max-w-2xl flex-col rounded-[var(--radius)] border border-[var(--border)] bg-[var(--bg-card)] shadow-[var(--card-shadow)]"
            >
              <div className="flex shrink-0 items-start justify-between gap-3 border-b border-[var(--border)] px-5 py-4">
                <div className="flex min-w-0 items-center gap-3">
                  <span aria-hidden className="flex h-12 w-12 shrink-0 items-center justify-center rounded-full bg-[var(--overlay-6)] text-sm font-semibold text-[var(--text-muted)]">
                    {initials(viewingContact.name)}
                  </span>
                  <div className="min-w-0">
                    <h2 id="contact-modal-title" className="truncate text-xl font-semibold">
                      {contactModalMode === "edit" ? `Edit ${viewingContact.name}` : viewingContact.name}
                    </h2>
                    <p className="truncate text-[13px] text-[var(--text-muted)]">
                      {[viewingContact.firm_or_company !== viewingContact.name ? viewingContact.firm_or_company : null, viewingContact.role === "investor" ? "Investor" : "Founder"]
                        .filter(Boolean)
                        .join(" · ")}
                      {viewingContact.joined_user_id ? " · On metatron" : ""}
                    </p>
                  </div>
                </div>
                <button
                  type="button"
                  onClick={closeContactModal}
                  className="flex h-9 w-9 shrink-0 items-center justify-center rounded-[10px] text-[var(--text-muted)] hover:bg-[var(--overlay-6)] hover:text-[var(--text)]"
                  aria-label="Close"
                >
                  <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" aria-hidden>
                    <path d="M18 6l-12 12" />
                    <path d="M6 6l12 12" />
                  </svg>
                </button>
              </div>

              <div className="min-h-0 flex-1 overflow-y-auto px-5 py-4">
                {contactModalMode === "reach" && token && only ? (
                  <ReachOut
                    key={viewingContact.id}
                    contactId={viewingContact.id}
                    token={token}
                    only={only}
                    typeReason={viewingContact.type_reason}
                    profileHref={`${base}/profile`}
                    left={Math.max(0, (reach?.limit ?? 0) - (reach?.used ?? 0))}
                    check={() => onCheckContact(viewingContact.id)}
                    confirmType={() => onConfirmContactType(viewingContact.id)}
                    saveEmail={(email) => onSaveContactEmail(viewingContact, email)}
                    onBack={() => setContactModalMode("view")}
                    onSent={(goesOut) => {
                      closeContactModal();
                      setNotice(`${goesOut ? `Your message to ${viewingContact.name} goes out ${goesOut}.` : `Sent to ${viewingContact.name}.`} Kevin will tell you when they answer.`);
                      void load();
                    }}
                  />
                ) : contactModalMode === "view" ? (
                  <div className="flex flex-col gap-4">
                    {only && (
                      <div className="flex flex-wrap items-center gap-3">
                        {typeBadge(viewingContact.type_check, viewingContact.type_confirmed)}
                        {viewingContact.type_reason && <span className="min-w-0 flex-1 text-[13px] text-[var(--text-muted)]">{viewingContact.type_reason}</span>}
                        {!viewingContact.type_check && !viewingContact.type_confirmed && (
                          <button
                            type="button"
                            onClick={() => void onCheckContact(viewingContact.id)}
                            disabled={checkingIds.has(viewingContact.id) || enrichmentCredits === 0}
                            className={btnSm}
                          >
                            {checkingIds.has(viewingContact.id) ? "Checking…" : "Check"}
                          </button>
                        )}
                        {!fits(only, viewingContact.type_check, viewingContact.type_confirmed) && (
                          <button type="button" onClick={() => void onConfirmContactType(viewingContact.id)} className={btnSm}>
                            {only === "investor" ? "Is an investor" : "Is a founder"}
                          </button>
                        )}
                      </div>
                    )}
                    {viewingContact.one_liner && <p className="text-sm leading-relaxed text-[var(--text-muted)]">{viewingContact.one_liner}</p>}
                    <dl className="grid gap-x-6 gap-y-3 sm:grid-cols-2">
                      {(
                        [
                          ["Email", viewingContact.email],
                          ["Sector", viewingContact.sector_focus],
                          ["Stage", viewingContact.stage_focus],
                          ["Ticket", viewingContact.ticket_size],
                          ["Location", viewingContact.geography],
                          ["Website", viewingContact.website],
                          ["LinkedIn", viewingContact.linkedin_url],
                        ] as const
                      ).map(([label, val]) => (
                        <div key={label} className="min-w-0">
                          <dt className="font-mono text-[10px] uppercase tracking-[0.12em] text-[var(--text-muted)]">{label}</dt>
                          <dd className="mt-0.5 text-sm">
                            {!val ? (
                              <span className="text-[var(--text-muted)]">—</span>
                            ) : label === "Website" ? (
                              <a href={webHref(val)} target="_blank" rel="noreferrer" className="break-all text-[var(--accent-fg)] hover:underline">
                                {val.replace(/^https?:\/\//, "")}
                              </a>
                            ) : label === "LinkedIn" ? (
                              <a href={webHref(val)} target="_blank" rel="noreferrer" className="text-[var(--accent-fg)] hover:underline">
                                View profile
                              </a>
                            ) : label === "Email" ? (
                              <a href={`mailto:${val}`} className="break-all text-[var(--accent-fg)] hover:underline">
                                {val}
                              </a>
                            ) : (
                              val
                            )}
                          </dd>
                        </div>
                      ))}
                    </dl>
                    {viewingContact.notes && (
                      <div className="flex flex-col gap-1.5">
                        <span className="font-mono text-[10px] uppercase tracking-[0.12em] text-[var(--text-muted)]">Notes</span>
                        <p className="max-h-40 overflow-y-auto whitespace-pre-wrap rounded-[10px] bg-[var(--overlay-3)] px-3 py-2 text-[13px] leading-relaxed text-[var(--text-muted)]">
                          {viewingContact.notes}
                        </p>
                      </div>
                    )}
                  </div>
                ) : (
                  <div className="grid gap-4 sm:grid-cols-2">
                    {(
                      [
                        ["name", "Name"],
                        ["firm_or_company", "Firm or company"],
                        ["email", "Email"],
                        ["linkedin_url", "LinkedIn"],
                        ["website", "Website"],
                        ["sector_focus", "Sector"],
                        ["stage_focus", "Stage"],
                        ["ticket_size", "Ticket size"],
                        ["geography", "Location"],
                      ] as const
                    ).map(([key, label]) => (
                      <label key={key} className={field}>
                        <span>{label}</span>
                        <input value={editForm[key]} onChange={(e) => setEditForm((ef) => ({ ...ef, [key]: e.target.value }))} className={input} />
                      </label>
                    ))}
                    <label className={`${field} sm:col-span-2`}>
                      <span>One-liner</span>
                      <textarea
                        value={editForm.one_liner}
                        onChange={(e) => setEditForm((ef) => ({ ...ef, one_liner: e.target.value }))}
                        rows={2}
                        className={`${input} resize-y`}
                      />
                    </label>
                    <label className={`${field} sm:col-span-2`}>
                      <span>Notes</span>
                      <textarea
                        value={editForm.notes}
                        onChange={(e) => setEditForm((ef) => ({ ...ef, notes: e.target.value }))}
                        rows={4}
                        className={`${input} resize-y`}
                      />
                    </label>
                  </div>
                )}
              </div>

              <div className={`${contactModalMode === "reach" ? "hidden" : "flex"} shrink-0 flex-wrap items-center gap-2 border-t border-[var(--border)] px-5 py-3`}>
                {contactModalMode === "view" ? (
                  <>
                    {isConnector && (
                      <a href={introduceHref(viewingContact)} className={btnPrimary}>
                        Introduce
                      </a>
                    )}
                    {only && reach && !reachOf(viewingContact.id) && (
                      <button type="button" onClick={() => setContactModalMode("reach")} className={btnPrimary}>
                        Ask Kevin to reach out
                      </button>
                    )}
                    {reachOf(viewingContact.id) && reachBadge(reachOf(viewingContact.id)!)}
                    <button type="button" onClick={() => openContactModalEdit(viewingContact)} className={btn}>
                      Edit
                    </button>
                    <span className="flex-1" />
                    <button type="button" onClick={() => void onArchive(viewingContact.id)} className={btn}>
                      Archive
                    </button>
                    <button type="button" onClick={() => void onDelete(viewingContact.id)} className={`${btn} text-[var(--danger)]`}>
                      Delete
                    </button>
                  </>
                ) : (
                  <>
                    {editMsg && (
                      <p role="alert" className="w-full text-[13px] text-[var(--danger)]">
                        {editMsg}
                      </p>
                    )}
                    <button type="button" onClick={() => void onSaveContactModal()} disabled={savingEdit} className={btnPrimary}>
                      {savingEdit ? "Saving…" : "Save"}
                    </button>
                    <button type="button" onClick={cancelContactModalEdit} disabled={savingEdit} className={btn}>
                      Cancel
                    </button>
                  </>
                )}
              </div>
            </div>
          </div>
        )}
      </div>
    </main>
  );
}

/** My Investors, My Founders or (connectors) My Network: contacts, spreadsheet import and enrichment, for every role. */
export default function MyNetwork({ role }: { role: NetworkRole }) {
  return (
    <Suspense fallback={null}>
      <MyNetworkInner role={role} />
    </Suspense>
  );
}
