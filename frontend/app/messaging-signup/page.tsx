"use client";

import { Suspense, useEffect, useState } from "react";
import { useSearchParams, useRouter } from "next/navigation";
import { API_BASE } from "@/lib/api";
import { setAccessToken } from "@/lib/tokenStore";
import { passwordMeetsRules } from "@/lib/passwordRules";
import { PasswordRules } from "@/components/PasswordRules";
import { PasswordInput } from "@/components/PasswordInput";
import { KEVIN_TELEGRAM, KEVIN_WHATSAPP } from "@/lib/kevinChannels";
import MetatronLoader from "@/components/MetatronLoader";

function MessagingSignupInner() {
  const params = useSearchParams();
  const router = useRouter();
  const token = params.get("token");

  const [step, setStep] = useState<"loading" | "set-password" | "error" | "done">("loading");
  const [error, setError] = useState<string | null>(null);
  const [jwt, setJwt] = useState<string | null>(null);
  const [role, setRole] = useState<string | null>(null);
  const [channel, setChannel] = useState<string | null>(null);
  const [password, setPassword] = useState("");
  const [confirm, setConfirm] = useState("");
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    if (!token) {
      setError("No token found. Message Kevin again to get a new link.");
      setStep("error");
      return;
    }
    // credentials: the API sets the refresh cookie on this response.
    fetch(`${API_BASE}/auth/messaging-signup?token=${encodeURIComponent(token)}`, { credentials: "include" })
      .then((r) => {
        if (!r.ok) throw new Error("invalid or expired link");
        return r.json();
      })
      .then((data: { token?: string; role?: string; channel?: string }) => {
        setJwt(data.token ?? null);
        setRole(data.role ?? null);
        setChannel(data.channel ?? null);
        setStep("set-password");
      })
      .catch(() => {
        setError("This link has expired. Your account is ready: set a password with Forgot password on the login page, or keep chatting with Kevin.");
        setStep("error");
      });
  }, [token]);

  async function handleSetPassword(e: React.FormEvent) {
    e.preventDefault();
    if (!passwordMeetsRules(password)) return setError("Your password doesn't meet the rules yet.");
    if (password !== confirm) return setError("Passwords do not match.");
    if (!jwt) return;
    setSaving(true);
    setError(null);
    try {
      const res = await fetch(`${API_BASE}/auth/change-password`, {
        method: "PUT",
        headers: {
          "Content-Type": "application/json",
          Authorization: `Bearer ${jwt}`,
        },
        body: JSON.stringify({ current_password: "", new_password: password }),
        credentials: "include",
      });
      if (!res.ok) throw new Error("Could not set password");
      const pair = (await res.json()) as { token: string };
      setAccessToken(pair.token);
      finish();
    } catch {
      setError("Could not set password. Please try again.");
    } finally {
      setSaving(false);
    }
  }

  const dashboard = role === "INVESTOR" ? "/investor" : role === "INTERMEDIARY" ? "/connector" : "/startup";
  const chatLink = channel === "whatsapp" ? KEVIN_WHATSAPP : channel === "telegram" ? KEVIN_TELEGRAM : null;
  const chatName = channel === "whatsapp" ? "WhatsApp" : "Telegram";

  // Opened from a WhatsApp or Telegram link: send them back to the chat
  // instead of loading the dashboard inside the app's browser.
  function finish() {
    if (chatLink) setStep("done");
    else router.replace(dashboard);
  }

  function skipPassword() {
    if (!jwt) return;
    setAccessToken(jwt);
    finish();
  }

  return (
    <main className="min-h-screen bg-[var(--bg)] flex items-center justify-center p-4">
      <div className="w-full max-w-md rounded-xl border border-[var(--border)] bg-[var(--bg-card)] p-8">
        <img src="/metatron-logo.png" alt="metatron" className="h-8 mb-6" />

        {step === "loading" && (
          <p className="text-sm text-[var(--text-muted)]">Verifying your link…</p>
        )}

        {step === "done" && chatLink && (
          <div className="flex flex-col gap-4">
            <h1 className="text-xl font-semibold text-[var(--text)]">You&apos;re all set</h1>
            <a
              href={chatLink}
              className="w-full rounded-xl bg-[var(--accent)] py-2.5 text-center text-sm font-semibold text-white hover:bg-[var(--accent-hover)]"
            >
              Back to Kevin on {chatName}
            </a>
            <button
              type="button"
              onClick={() => router.replace(dashboard)}
              className="w-full text-xs text-[var(--text-muted)] hover:text-[var(--text)]"
            >
              Open dashboard
            </button>
          </div>
        )}

        {step === "error" && (
          <div>
            <h1 className="text-xl font-semibold text-[var(--text)] mb-2">Link expired</h1>
            <p className="text-sm text-[var(--text-muted)]">{error}</p>
          </div>
        )}

        {step === "set-password" && (
          <div>
            <h1 className="text-xl font-semibold text-[var(--text)] mb-1">Set your password</h1>
            <p className="text-sm text-[var(--text-muted)] mb-6">
              Your account is ready. Set a password to log in from any device.
            </p>
            <form onSubmit={handleSetPassword} className="space-y-4">
              <div>
                <label className="block text-xs text-[var(--text-muted)] mb-1">Password</label>
                <PasswordInput
                  value={password}
                  onChange={(e) => setPassword(e.target.value)}
                  className="w-full rounded-lg border border-[var(--border)] bg-[var(--overlay-4)] px-3 py-2 text-sm text-[var(--text)] outline-none focus:border-[var(--accent)]"
                  autoComplete="new-password"
                />
              </div>
              <PasswordRules password={password} />
              <div>
                <label className="block text-xs text-[var(--text-muted)] mb-1">Confirm password</label>
                <PasswordInput
                  value={confirm}
                  onChange={(e) => setConfirm(e.target.value)}
                  className="w-full rounded-lg border border-[var(--border)] bg-[var(--overlay-4)] px-3 py-2 text-sm text-[var(--text)] outline-none focus:border-[var(--accent)]"
                  placeholder="Repeat password"
                />
              </div>
              {error && <p className="text-xs text-red-400">{error}</p>}
              <button
                type="submit"
                disabled={saving}
                className="w-full rounded-xl bg-[var(--accent)] py-2.5 text-sm font-semibold text-white hover:bg-[var(--accent-hover)] disabled:opacity-50"
              >
                {saving ? "Saving…" : "Set password"}
              </button>
              <button
                type="button"
                onClick={skipPassword}
                className="w-full text-xs text-[var(--text-muted)] hover:text-[var(--text)] mt-1"
              >
                Skip for now
              </button>
            </form>
          </div>
        )}
      </div>
    </main>
  );
}

export default function MessagingSignupPage() {
  return (
    <Suspense
      fallback={
        <div className="min-h-screen bg-[var(--bg)] flex items-center justify-center">
          <MetatronLoader />
        </div>
      }
    >
      <MessagingSignupInner />
    </Suspense>
  );
}
