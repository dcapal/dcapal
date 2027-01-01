/** Words the number of search results for a screen-reader announcement. */
export type ResultCountText = (count: number) => string;

/** English default for {@link ResultCountText}. */
export const formatResultCount: ResultCountText = (count) =>
  count === 1 ? "1 result" : `${count} results`;
