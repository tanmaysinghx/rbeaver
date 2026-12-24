/** A section of the guide; `id` and `title` are empty for the text above the first heading. */
export interface Entry {
  slug: string;
  page: string;
  id: string;
  title: string;
  text: string;
}

export interface Hit extends Entry {
  /** The text around the first match, cut in three so that the match can be marked. */
  before: string;
  match: string;
  after: string;
}

const AROUND = 60;

/** The sections that contain every word of `query`, best first: words in headings count more than words in the text. */
export function search(entries: Entry[], query: string, limit = 8): Hit[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) return [];
  const scored: { score: number; hit: Hit }[] = [];
  for (const e of entries) {
    const [title, page, text] = [e.title, e.page, e.text].map((s) => s.toLowerCase());
    let score = 0;
    for (const w of words) {
      const s =
        (title.includes(w) ? 10 : 0) + (title.startsWith(w) ? 5 : 0) + (page.includes(w) ? (e.id ? 2 : 14) : 0) + (text.includes(w) ? 1 : 0);
      if (!s) {
        score = 0;
        break;
      }
      score += s;
    }
    if (!score) continue;
    const word = words.find((w) => text.includes(w)) ?? '';
    const at = word ? text.indexOf(word) : 0;
    const from = at > AROUND ? e.text.indexOf(' ', at - AROUND) + 1 : 0;
    const to = at + word.length;
    scored.push({
      score,
      hit: {
        ...e,
        before: (from ? '… ' : '') + e.text.slice(Math.min(from, at), at),
        match: e.text.slice(at, to),
        after: e.text.slice(to, to + AROUND * 1.5) + (e.text.length > to + AROUND * 1.5 ? ' …' : ''),
      },
    });
  }
  return scored.sort((a, b) => b.score - a.score).slice(0, limit).map((s) => s.hit);
}
