import {
  Body,
  Container,
  Head,
  Heading,
  Hr,
  Html,
  Img,
  Link,
  Preview,
  Section,
  Text,
} from "@react-email/components";
import * as React from "react";

export interface InvestorMatchCard {
  id: string;
  company_name: string | null;
  sector: string | null;
  stage: string | null;
  /** "You meet 3 of their 4 criteria"; empty when they gave none. */
  criteria?: string | null;
  angel_score: number | null;
  reason: string | null;
  deep_link: string;
  /** Shown in an earlier digest. */
  repeat: boolean;
}

interface InvestorWeeklyMatchesProps {
  weekDate: string;
  tier: "free" | "basic" | "pro";
  matches: InvestorMatchCard[];
  unsubscribeUrl: string;
  platformUrl: string;
  /** Paid plans can be bought; the upgrade box is hidden until then. */
  paymentsEnabled?: boolean;
}

export default function InvestorWeeklyMatches({
  weekDate = "13 May 2026",
  tier = "basic",
  matches = [],
  unsubscribeUrl = "#",
  platformUrl = "https://kevin.metatron.id",
  paymentsEnabled = false,
}: InvestorWeeklyMatchesProps) {
  const showUpgrade = tier === "free" && paymentsEnabled;
  const matchCard = (m: InvestorMatchCard) => (
    <Section key={m.id} style={card}>
      <Text style={companyName}>{m.company_name || "Founder"}</Text>
      {(m.sector || m.stage) && (
        <Text style={metaText}>{[m.sector, m.stage].filter(Boolean).join(" · ")}</Text>
      )}
      <Text style={scoreText}>{[m.criteria, m.angel_score != null ? `Angel Score ${m.angel_score}` : null].filter(Boolean).join(" · ")}</Text>
      {m.reason && <Text style={blurbText}>{m.reason}</Text>}
      <Link href={`${platformUrl}${m.deep_link}`} style={matchButton}>
        View pitch
      </Link>
    </Section>
  );

  return (
    <Html>
      <Head>
        <style dangerouslySetInnerHTML={{ __html: "@import url(https://fonts.googleapis.com/css2?family=Geist:wght@400;600&family=Geist+Mono&family=Instrument+Serif&display=swap);" }} />
      </Head>
      <Preview>Your weekly founder matches for {weekDate}</Preview>
      <Body style={body}>
        <Container style={container}>
          <Section style={header}>
            <Img
              src="https://metatron.id/metatron-logo.png"
              alt="metatron"
              height={42}
              style={{ margin: "0 auto" }}
            />
          </Section>

          <Heading style={heading}>Your weekly founder matches</Heading>
          <Text style={subheading}>Week of {weekDate}</Text>

          {matches.filter((m) => !m.repeat).map(matchCard)}

          {matches.some((m) => m.repeat) && (
            <Text style={sectionTitle}>Still worth a look</Text>
          )}
          {matches.filter((m) => m.repeat).map(matchCard)}

          {showUpgrade && (
            <Section style={upgradeSection}>
              <Text style={upgradeText}>
                Upgrade to Basic for 3 founder matches a week.
              </Text>
              <Link
                href={`${platformUrl}/investor/settings/subscription`}
                style={upgradeButton}
              >
                Upgrade
              </Link>
            </Section>
          )}

          <Section style={directorySection}>
            <Text style={directoryText}>
              See every startup on metatron, not just this week's matches —
              decks, Angel Score, and Community Score, all public.
            </Text>
            <Link href={`${platformUrl}/startups`} style={matchButton}>
              Browse the public directory
            </Link>
          </Section>

          <Hr style={divider} />
          <Text style={footer}>
            You are receiving this because you signed up on metatron and opted
            in to weekly match emails.
            <br />
            <Link href={unsubscribeUrl} style={unsubLink}>
              Unsubscribe
            </Link>
            {" · "}— The metatron team
          </Text>
        </Container>
      </Body>
    </Html>
  );
}

const body: React.CSSProperties = {
  backgroundColor: "#f6f4ef",
  fontFamily: "'Geist',Arial,Helvetica,sans-serif",
  margin: 0,
  padding: 0,
};

const container: React.CSSProperties = {
  maxWidth: "560px",
  margin: "0 auto",
  padding: "40px 20px",
};

const header: React.CSSProperties = {
  textAlign: "center" as const,
  marginBottom: "32px",
};

const heading: React.CSSProperties = {
  color: "#15151a",
  fontFamily: "'Instrument Serif',Georgia,'Times New Roman',serif",
  fontSize: "32px",
  fontWeight: 400,
  textAlign: "center" as const,
  margin: "0 0 4px",
};

const subheading: React.CSSProperties = {
  color: "#66656e",
  fontSize: "14px",
  textAlign: "center" as const,
  margin: "0 0 28px",
};

const card: React.CSSProperties = {
  backgroundColor: "#ffffff",
  border: "1px solid #e3dfd6",
  borderRadius: "16px",
  padding: "20px 24px",
  marginBottom: "12px",
};

const companyName: React.CSSProperties = {
  color: "#15151a",
  fontSize: "16px",
  fontWeight: 600,
  margin: "0 0 4px",
};

const metaText: React.CSSProperties = {
  color: "#66656e",
  fontSize: "13px",
  margin: "0 0 6px",
};

const scoreText: React.CSSProperties = {
  color: "#66656e",
  fontSize: "13px",
  margin: "0 0 8px",
  fontFamily: "'Geist Mono',ui-monospace,Menlo,monospace",
};

const blurbText: React.CSSProperties = {
  color: "#3d3c45",
  fontSize: "14px",
  lineHeight: "1.5",
  margin: "0 0 14px",
};

const matchButton: React.CSSProperties = {
  display: "inline-block",
  backgroundColor: "#5a4ad4",
  color: "#ffffff",
  borderRadius: "999px",
  padding: "10px 20px",
  fontSize: "14px",
  fontWeight: 600,
  textDecoration: "none",
};

const upgradeSection: React.CSSProperties = {
  textAlign: "center" as const,
  padding: "24px 0",
};

const upgradeText: React.CSSProperties = {
  color: "#66656e",
  fontSize: "14px",
  marginBottom: "16px",
};

const upgradeButton: React.CSSProperties = {
  display: "inline-block",
  backgroundColor: "#5a4ad4",
  color: "#ffffff",
  borderRadius: "999px",
  padding: "14px 28px",
  fontSize: "16px",
  fontWeight: 600,
  textDecoration: "none",
};

const directorySection: React.CSSProperties = {
  textAlign: "center" as const,
  padding: "12px 0 24px",
};

const directoryText: React.CSSProperties = {
  color: "#66656e",
  fontSize: "13px",
  marginBottom: "12px",
};

const divider: React.CSSProperties = {
  borderColor: "#e3dfd6",
  margin: "28px 0",
};

const footer: React.CSSProperties = {
  color: "#66656e",
  fontSize: "12px",
  lineHeight: "1.6",
  textAlign: "center" as const,
};

const unsubLink: React.CSSProperties = {
  color: "#5a4ad4",
  textDecoration: "underline",
};

const sectionTitle: React.CSSProperties = {
  color: "#66656e",
  fontSize: "12px",
  fontFamily: "'Geist Mono',ui-monospace,Menlo,monospace",
  textTransform: "uppercase" as const,
  letterSpacing: "0.1em",
  margin: "24px 0 12px",
};
