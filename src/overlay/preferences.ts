import type { ToolId } from "./tools";

export interface AnnotationStyle { color: string; width: number }
export type AnnotationPreferences = Partial<Record<ToolId, AnnotationStyle>>;
const DEFAULT: AnnotationStyle = { color: "#ff5a3c", width: 4 };

/** Session edits win over a late settings read. Saves are serialized and coalesced. */
export class PreferenceStore {
  private values: AnnotationPreferences = {};
  private edited = new Set<ToolId>();
  private revision = 0;
  private saving = false;
  hydrate(values: AnnotationPreferences) {
    for (const [key, value] of Object.entries(values)) if (!this.edited.has(key as ToolId)) this.values[key as ToolId] = value;
  }
  get(tool: ToolId): AnnotationStyle { return { ...(this.values[tool] ?? DEFAULT) }; }
  set(tool: ToolId, change: Partial<AnnotationStyle>) {
    this.values[tool] = { ...this.get(tool), ...change }; this.edited.add(tool); this.revision++;
  }
  async save(write: (values: AnnotationPreferences) => Promise<unknown>, error: (e: unknown) => void) {
    if (this.saving) return;
    this.saving = true;
    try {
      let saved: number;
      do {
        saved = this.revision;
        await write(structuredClone(this.values));
      } while (saved !== this.revision);
    } catch (e) { error(e); }
    finally { this.saving = false; }
  }
}
export const annotationPreferences = new PreferenceStore();
