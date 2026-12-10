/**
 * Lets a `Page`'s column run the pane's full height, so a page empty state centers in the window and the chat's
 * composer can sit at the bottom edge however short the thread is. It reaches the column through the data
 * attributes `Page` sets; until `Page` has a `fill` option of its own (or a pinned `footer`), this is the one place
 * that does it.
 */
export const FILL = "[&_[data-page-column]]:min-h-full [&_[data-page-column]>:last-child]:flex-1";
