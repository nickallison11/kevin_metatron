import SwiftUI

/// The plan someone has and how much of it is used. Nothing is sold here:
/// Apple has its own rules for that.
struct PlanView: View {
    @Environment(Session.self) private var session
    @Environment(Book.self) private var book
    let me: Me
    private struct Status: Decodable {
        /// The plan level, despite the name.
        let subscriptionTier, subscriptionStatus, subscriptionPeriodEnd, pendingDowngradeTo: String?
        let cancelAtPeriodEnd: Bool?
    }
    private struct Usage: Decodable { let messagesToday: Int; let dailyLimit, aiUsagePercent: Int?; let aiUsageRenews: String? }
    private struct Invoice: Decodable, Identifiable { let id: String; let amount: Double; let currency, paymentMethod, tier, periodStart, periodEnd, createdAt: String }
    @State private var status: Status?
    @State private var usage: Usage?
    @State private var invoices: [Invoice] = []
    @State private var problem: String?

    private var paid: Bool { me.isBasic || me.isPro }
    private var features: [String] {
        guard me.kind != .connector else { return [] }
        let founder = me.kind == .founder, who = founder ? "investor" : "founder"
        if !paid {
            return ["Kevin on WhatsApp, Telegram or your own AI", "Kevin on fast AI models"]
                + (founder ? ["Profile and pitch deck, read by Kevin", "Angel Score"] : ["Browse founder profiles and decks"]) + ["1 \(who) match a week"]
        }
        return [me.isPro ? "Kevin on our most capable AI models" : "Kevin on stronger AI models", "Voice replies from Kevin",
                "\(me.isPro ? 10 : 3) \(who) matches a week", "Strong-match alerts", "\(me.isPro ? 50 : 20) search results with details",
                "Kevin fills in your profile from your \(founder ? "deck, " : "")website or LinkedIn"] + (founder ? ["Full Angel Score breakdown"] : [])
    }

    var body: some View {
        Page {
            if let status {
                Card {
                    HStack { Text(me.plan).font(.serif(30)); Spacer(); if paid { Chip("Active", color: .good) } }
                    if paid, let end = status.subscriptionPeriodEnd?.day {
                        if let next = status.pendingDowngradeTo.filled { Text("Changes to \(next.capitalized) on \(end)").foregroundStyle(Color.muted) }
                        else { Text(status.cancelAtPeriodEnd == true ? "Cancelled. Ends \(end)" : "Active until \(end)").foregroundStyle(Color.muted) }
                    }
                    ForEach(features, id: \.self) { f in
                        HStack(alignment: .firstTextBaseline, spacing: 10) {
                            Image(systemName: "checkmark").font(.system(size: 12, weight: .semibold)).foregroundStyle(Color.brandText).accessibilityHidden(true)
                            Text(f).fixedSize(horizontal: false, vertical: true)
                        }
                    }
                }
                if let usage {
                    Card {
                        if let percent = usage.aiUsagePercent {
                            bar("Kevin this month", "\(percent)%", Double(percent) / 100)
                            if let r = usage.aiUsageRenews { Text("Renews \(r)").font(.ui(13)).foregroundStyle(Color.muted) }
                        } else if let limit = usage.dailyLimit {
                            bar("Messages to Kevin today", "\(usage.messagesToday) of \(limit)", Double(usage.messagesToday) / Double(max(limit, 1)))
                        } else { Fact("Messages to Kevin today", "\(usage.messagesToday)") }
                    }
                }
                if !invoices.isEmpty {
                    Card {
                        Eyebrow("Invoices")
                        ForEach(invoices) { i in
                            if i.id != invoices.first?.id { Divider().overlay(Color.line) }
                            HStack(alignment: .firstTextBaseline) {
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(i.createdAt.day ?? "").font(.ui(15, "Medium"))
                                    if let a = i.periodStart.day, let b = i.periodEnd.day { Text("\(a) – \(b)").font(.ui(13)).foregroundStyle(Color.muted) }
                                }
                                Spacer()
                                VStack(alignment: .trailing, spacing: 2) {
                                    Text("\(i.currency) \(i.amount.formatted(.number.precision(.fractionLength(2)).locale(.english)))").font(.ui(15, "Medium"))
                                    Text(i.paymentMethod.capitalized).font(.ui(13)).foregroundStyle(Color.muted)
                                }
                            }
                        }
                    }
                }
                if paid { Text("Billing is managed on the metatron website.").font(.ui(13)).foregroundStyle(Color.muted) }
            } else { Waiting(problem: problem, retry: load) }
        }
        .navigationTitle("Plan").navigationBarTitleDisplayMode(.inline)
        .task { await load() }.refreshable { await load() }
    }

    private func bar(_ label: String, _ value: String, _ share: Double) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack { Text(label).font(.ui(15, "Medium")); Spacer(); Text(value).foregroundStyle(Color.muted) }
            GeometryReader { g in
                Capsule().fill(Color.tint)
                Capsule().fill(Color.brand).frame(width: g.size.width * min(max(share, 0.02), 1))
            }.frame(height: 6).accessibilityHidden(true)
        }.accessibilityElement(children: .combine)
    }

    private func load() async {
        problem = nil
        // Usage and invoices may fail without hiding the plan.
        async let u: Usage? = try? API.shared.get("/kevin/usage")
        async let i: [Invoice]? = try? API.shared.get("/subscriptions/invoices")
        do { status = try await book.request { try await API.shared.get("/subscriptions/status") } }
        catch is CancellationError {} catch { problem = error.localizedDescription }
        if let u = await u { usage = u }
        if let i = await i { invoices = i }
    }
}

extension String {
    /// "2026-12-23 10:15:00+00" → "23 Dec 2026".
    var day: String? {
        (try? Date(String(prefix(10)), strategy: .iso8601.year().month().day()))?.formatted(Date.FormatStyle(timeZone: .gmt).day().month().year().locale(.english))
    }
}
