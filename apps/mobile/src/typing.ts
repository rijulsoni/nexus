/** Splits text into the pieces that one press of Backspace removes: a whole emoji, or one
 *  character of anything else. */
function pieces(text: string): string[] {
  const out: string[] = [];
  let joined = false;
  let flags = 0;
  for (const char of text) {
    const code = char.codePointAt(0)!;
    const flag = code >= 0x1f1e6 && code <= 0x1f1ff;
    const extends_ =
      code === 0x200d || // joins two emoji into one
      code === 0xfe0f || // asks for the emoji form
      code === 0x20e3 || // keycap
      (code >= 0x1f3fb && code <= 0x1f3ff) || // skin tone
      (code >= 0x300 && code <= 0x36f); // accents
    if (out.length && (extends_ || (joined && code > 0x2000) || (flag && flags % 2 === 1))) {
      out[out.length - 1] += char;
    } else out.push(char);
    joined = code === 0x200d;
    flags = flag ? flags + 1 : 0;
  }
  return out;
}

/** What to erase and then type so that `before` becomes `after`. Phone keyboards rewrite
 *  whole words while correcting, suggesting and dictating, so this looks only at the text. */
export function edits(before: string, after: string): { erase: number; add: string } {
  const old = pieces(before);
  const now = pieces(after);
  let same = 0;
  while (same < old.length && same < now.length && old[same] === now[same]) same++;
  return { erase: old.length - same, add: now.slice(same).join("") };
}
