/** What the app did last with a file, to find where a phone fails. Never names or contents. */
let last: string | undefined;

/** Also shown in the `npm start` terminal. */
export function step(what: string) {
  last = what;
  if (__DEV__) console.log(`[receive] ${what}`);
}
export const lastStep = () => last;
