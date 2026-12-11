// Keep in step with `password_meets_rules` / `is_common_password` in
// backend/src/routes/auth.rs. Since 2026-12-08: length plus a common-password
// block, no character-type rules (NIST SP 800-63B).
const COMMON_PASSWORDS = new Set([
  "1234567890", "0123456789", "0987654321", "9876543210", "12345678910", "123456789a",
  "a123456789", "1234567890a", "qwertyuiop", "qwertyuiop1", "qwerty1234", "qwerty12345",
  "qwerty123456", "1q2w3e4r5t", "1q2w3e4r5t6y", "1qaz2wsx3edc", "q1w2e3r4t5", "zaq12wsxcde3",
  "asdfghjkl1", "asdfghjkl;", "zxcvbnm123", "password12", "password123", "password1234",
  "password12345", "password!1", "password1!", "passw0rd123", "p@ssw0rd123", "p@ssword123",
  "passwordpassword", "iloveyou12", "iloveyou123", "iloveyou1234", "abcdefghij", "abcdefghijk",
  "abc1234567", "abcd123456", "abcde12345", "abcdef1234", "letmein123", "welcome123",
  "welcome1234", "changeme123", "trustno1234", "football123", "baseball123", "superman123",
  "starwars123", "sunshine123", "princess123", "dragon1234", "monkey1234", "michael123",
  "computer123", "internet123", "administrator", "admin12345", "admin123456", "useruser12",
  "metatron123", "metatron1234", "kevinkevin", "kevin12345", "qwertyqwerty", "1111111111",
]);

export function isCommonPassword(p: string): boolean {
  const s = p.toLowerCase().replace(/\s/g, "");
  if (COMMON_PASSWORDS.has(s)) return true;
  const c = [...s];
  for (let block = 1; block <= 3; block++) {
    if (c.length >= block * 3 && c.every((ch, i) => ch === c[i % block])) return true;
  }
  const code = (ch: string) => ch.charCodeAt(0);
  const up = c.every((ch, i) => i === 0 || code(ch) - code(c[i - 1]) === 1 || (c[i - 1] === "9" && ch === "0"));
  const down = c.every((ch, i) => i === 0 || code(c[i - 1]) - code(ch) === 1);
  if (up || down) return true;
  for (const base of ["password", "passw0rd", "p@ssw0rd", "qwerty", "letmein", "welcome", "iloveyou"]) {
    if (s.startsWith(base) && !/\p{L}/u.test(s.slice(base.length))) return true;
  }
  return false;
}

export const PASSWORD_RULES: { label: string; ok: (p: string) => boolean }[] = [
  { label: "10+ characters", ok: (p) => [...p].length >= 10 },
  { label: "Not a common password", ok: (p) => p.length > 0 && !isCommonPassword(p) },
];

export function passwordMeetsRules(p: string): boolean {
  return PASSWORD_RULES.every((r) => r.ok(p));
}
