// Talking to Lumit's servers from the page that sells Pro. It is the same
// account the application uses, with the same email and password sign-in, so
// the password never leaves the browser: what is sent is a key stretched from
// it, exactly as the application stretches it (flutter_ui/lib/state/account.dart,
// `passwordKey`). Nothing is kept in the browser. The sign-in lasts as long as
// the checkout takes to start and is ended once it has.
export const CLOUD: string = import.meta.env.PUBLIC_CLOUD_URL ?? "https://cloud.lumitlab.com";

const utf8 = (s: string) => new TextEncoder().encode(s);
const hex = (b: ArrayBuffer) => [...new Uint8Array(b)].map((x) => x.toString(16).padStart(2, "0")).join("");

/** PBKDF2 with SHA-256, 600,000 rounds, salted by the address. */
export async function passwordKey(email: string, password: string): Promise<string> {
  const salt = await crypto.subtle.digest("SHA-256", utf8(`lumit-cloud/v1/${email.trim().toLowerCase()}`));
  const base = await crypto.subtle.importKey("raw", utf8(password), "PBKDF2", false, ["deriveBits"]);
  const bits = await crypto.subtle.deriveBits({ name: "PBKDF2", hash: "SHA-256", salt, iterations: 600000 }, base, 256);
  return hex(bits);
}

export type Failure = { error: string };

/** The server's answer, or `{ error }` with what it refused with, or `offline`. */
export async function call<T = Record<string, unknown>>(path: string, body: object, token?: string): Promise<T | Failure> {
  try {
    const reply = await fetch(CLOUD + path, {
      method: "POST",
      headers: { "Content-Type": "application/json", ...(token ? { Authorization: `Bearer ${token}` } : {}) },
      body: JSON.stringify(body),
    });
    const data = (await reply.json().catch(() => ({}))) as Record<string, unknown>;
    if (!reply.ok) return { error: typeof data.error === "string" ? data.error : "server_error" };
    return data as T;
  } catch {
    return { error: "offline" };
  }
}

export const failed = (r: unknown): r is Failure => !!r && typeof r === "object" && "error" in r;

/** Something a person can read for each way the server says no. */
export const why: Record<string, string> = {
  bad_credentials: "That email and password do not match.",
  bad_email: "That does not look like an email address.",
  bad_name: "Enter a name, up to 40 characters.",
  bad_code: "That code is not right, or has run out.",
  need_birth_date: "Enter your date of birth.",
  too_young: "You are too young for a Lumit account.",
  slow_down: "Too many tries. Wait a few minutes and try again.",
  already_pro: "This account already has Lumit Pro.",
  billing_off: "Checkout is not open yet. Pro can be bought in Lumit.",
  billing_unavailable: "Checkout could not be started. Try again in a moment.",
  offline: "Could not reach Lumit's servers.",
  server_error: "Something went wrong on our side. Try again in a moment.",
};
