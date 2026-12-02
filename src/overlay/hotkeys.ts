export function specMatchesKey(e: KeyboardEvent, spec: string): boolean {
  const parts = spec.split(/[+\-]/).map(s => s.trim().toLowerCase()).filter(Boolean);
  if (!parts.length) return false;
  const key = parts[parts.length - 1]!.replace(/^key/, "");
  const mods = new Set(parts.slice(0, -1));
  const wantCtrl = mods.has("ctrl") || mods.has("control");
  const wantAlt = mods.has("alt") || mods.has("option");
  const wantShift = mods.has("shift");
  const wantMeta = mods.has("meta") || mods.has("cmd") || mods.has("super") || mods.has("win");
  if (!!e.ctrlKey !== wantCtrl || !!e.altKey !== wantAlt || !!e.shiftKey !== wantShift || !!e.metaKey !== wantMeta) return false;
  return e.key.toLowerCase() === key || e.code.toLowerCase() === `key${key}`;
}
