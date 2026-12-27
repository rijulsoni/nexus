/** The folders that a file belongs into, each with a visible, plain name. */
export function safeFolders(within: string): string[] {
  return within.split("/").filter(Boolean).slice(0, 20).map(safeName);
}

/** A visible, plain file name, whatever the computer sent. */
export function safeName(name: string): string {
  const plain = (name.split(/[/\\]/).pop() ?? "")
    // Control characters, ones that reorder text, and ones with a meaning in file links.
    .replace(/[\u0000-\u001f\u007f-\u009f\u200e\u200f\u202a-\u202e\u2066-\u2069]/g, "")
    .replace(/[<>:"|?*%#]/g, "_")
    .replace(/^[.\s]+|[.\s]+$/g, "");
  const dot = plain.lastIndexOf(".");
  const end = dot > 0 && plain.length - dot <= 12 ? plain.slice(dot) : "";
  const stem = [...plain.slice(0, plain.length - end.length)].slice(0, 60).join("");
  return (stem || "file") + end;
}
