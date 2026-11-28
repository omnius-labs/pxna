# A Touch That Starts on an Element With `touch-action: none` Gets No Browser Panning, and `overscroll-behavior` Stops Pull-to-Refresh Only on the Viewport

**Source: Literature only** (MDN `touch-action`, last modified 2026-04-20; MDN `overscroll-behavior`, last modified 2026-10-13; Chrome for Developers, "Take control of your scroll: customizing pull-to-refresh and overflow effects", undated / referenced 2026-11-28)

One item of [knowledge.md](../knowledge.md).

## Fact

By default the browser handles panning and pinching itself. `touch-action: none` disables the browser's handling of all panning and zooming gestures for a touch on the element, and the browser intersects the values of the touched element and its ancestors, so an ancestor cannot turn them back on.
`overscroll-behavior: contain` keeps scrolls from chaining to the ancestors of the scroll container it is set on. Chrome disables pull-to-refresh only when it is set on the element that defines the viewport, usually `<html>` or `<body>`; on an inner element it does not stop the page's pull-to-refresh.

## Basis

MDN's [touch-action](https://developer.mozilla.org/en-US/docs/Web/CSS/touch-action) defines `none` as "Disable browser handling of all panning and zooming gestures" and states the intersection with ancestors. MDN's [overscroll-behavior](https://developer.mozilla.org/en-US/docs/Web/CSS/overscroll-behavior) states that the property applies only to scroll containers. The [Chrome article](https://developer.chrome.com/blog/overscroll-behavior), for Chrome 63 and later, disables pull-to-refresh by preventing scroll chaining "on the entire viewport-defining element", with `body { overscroll-behavior-y: contain; }` as its example.
Chromium's mobile emulation in playwright-cli has no pull-to-refresh, so when the viewer's touch gestures were built, a swipe down at the top of the page could confirm only the computed `touch-action: none` and `overscroll-behavior: contain` of the image area and that the page did not scroll. It has not been tried on a real phone.

## Implication

The viewer's image area keeps pull-to-refresh and page scrolling from starting on it ([Client Design §3.4](../design/client.md#34-viewer)) through its `touch-action: none`; its `overscroll-behavior: contain` does not stop pull-to-refresh by itself, because the image area is not the viewport.
