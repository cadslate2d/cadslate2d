// Where a submenu opens (#587): at the right of its item, and never outside
// the window, where the pointer cannot reach it.

/** A box on the screen, as `getBoundingClientRect` gives it. */
export interface Box {
  readonly left: number;
  readonly top: number;
  readonly width: number;
  readonly height: number;
}

/**
 * The corner of a submenu that the styles put at `list`, beside its `item`:
 * there when it fits, else at the item's left, and in a window with room on
 * neither side against the window's right edge. One that would pass the
 * bottom moves up by as much. One larger than the window keeps its first
 * entries in view.
 */
export function submenuCorner(
  list: Box,
  item: Box,
  view: { readonly width: number; readonly height: number },
): { left: number; top: number } {
  const inside = (at: number, size: number, room: number) => Math.max(0, Math.min(at, room - size));
  const fits = list.left + list.width <= view.width;
  const beside = item.left - list.width;
  return {
    left: fits || beside < 0 ? inside(list.left, list.width, view.width) : beside,
    top: inside(list.top, list.height, view.height),
  };
}
