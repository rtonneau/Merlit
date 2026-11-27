// A click of the user that allows one thing, once: `mark()` on the click, `take()` is true for the
// first caller after it. A view that mounts again later finds nothing to take.
export function oneUse() {
  let marked = false;
  return {
    mark() {
      marked = true;
    },
    take() {
      const was = marked;
      marked = false;
      return was;
    },
  };
}
