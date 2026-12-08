# Web UI Design

## 1. About This Document

This document covers the rules that every screen of the web client follows, whatever the screen: how state is shown, how keys and text input behave, where errors appear, how large targets are on narrow screens, and how text and motion adapt.
The intended readers are developers and AI agents who build or review a screen of the web client.
It assumes the vocabulary of [terms.md](../terms.md).
The definitions of words are not in this document.

### 1.1 Division of Responsibility Between Documents

| Document | What it covers |
| --- | --- |
| This document | The rules shared by every screen, the measures they take from WCAG 2.2, the reasons for adoption, the remaining work to meet them |
| [Client Design](./client.md) | What each screen shows and how it behaves, including which operations a narrow screen offers |
| [design.md](../design.md) | Pxna's overall scope, the single owner, and how the web client is served |
| [terms.md](../terms.md) | Definitions of terms |
| [issues.md](../issues.md) | Clear defects confirmed in code and handling policies |

The entry point of the design document family is [design.md](../design.md).

### 1.2 Tense of This Document

§1 through §7 describe the completed form in the present tense.
The gap between the current code and the completed form, and the remaining work in dependency order, are gathered in §9.
If you want to know what works now, read §9 first.

## 2. Responsibilities and Boundaries

[Client Design](./client.md) decides what a screen shows and what an operation does; this document decides how any screen shows state, takes input, and reports errors.
When a new screen or control is built, Client Design says what it is, and this document says what it must satisfy.

The numbers in these rules come from the success criteria of WCAG 2.2 (https://www.w3.org/TR/WCAG22/), cited where each rule is stated.
**The web client does not claim conformance to any WCAG level.** The rules take the criteria that bear on the concerns below and leave the others, such as captions for videos, outside this document (§8.1 "Take Measures from WCAG 2.2 Without Claiming Conformance").

The rules assume the premises of [design.md §2](../design.md#2-what-pxna-is): one owner, who organizes on a desktop browser and views on a phone ([Client Design §2](./client.md#2-responsibilities-and-boundaries)).
§6.2 depends on the single owner; if Pxna gains other users, it is the first rule to revisit.

| Matter | Authoritative source |
| --- | --- |
| Which operations each screen offers, and which a narrow screen leaves out | [Client Design §3](./client.md#3-screens) |
| The color scheme following the OS's light and dark setting | [Client Design §3.1](./client.md#31-web) |
| The UI parts (shadcn/ui) and the icon set | [Client Design §5.1](./client.md#use-shadcnui-for-parts-such-as-menus-and-dialogs) |

## 3. Showing State

### 3.1 Color Tokens

Components take colors from the semantic tokens of [index.css](../../ui-web/src/index.css) (`background`, `foreground`, `primary`, `accent`, `muted`, `border`, `ring`, `destructive`, and their pairs), not from raw color values.
Each token has a light and a dark value, and every rule below holds in both schemes; a pair is checked in each scheme, because a value that passes in one does not carry over to the other.

Text against its background has a contrast of at least 4.5:1 (WCAG 2.2 success criterion 1.4.3, https://www.w3.org/TR/WCAG22/#contrast-minimum).
What identifies a component or its state, such as a border, a focus ring, or a selection mark, has at least 3:1 against the colors next to it (1.4.11, https://www.w3.org/TR/WCAG22/#non-text-contrast).

### 3.2 Selection

A selected tile shows a check mark in a corner of its thumbnail and a frame in `primary` around the tile.
A selected list row shows the same check mark and a background color.
The check mark is what tells selection apart: it does not depend on color (1.4.1, https://www.w3.org/TR/WCAG22/#use-of-color), and it stays visible over any thumbnail, which covers most of a tile.
The check mark sits on a filled circle of its own, so that it reaches 3:1 whatever the thumbnail under it, and the frame reaches 3:1 against the page (§3.1).

### 3.3 Focus

The element with keyboard focus shows a ring (2.4.7, https://www.w3.org/TR/WCAG22/#focus-visible).
The ring reaches 3:1 against the page and against a selected tile's background, and differs from the selection frame in color or in offset, so that a focused selected tile shows both.
Sticky parts such as the toolbar and the status bar never cover the whole of the focused element (2.4.11, https://www.w3.org/TR/WCAG22/#focus-not-obscured-minimum); the listings scroll the focused tile or row into view.

### 3.4 Other States

An Entry that is cut and not yet pasted is shown faintly ([Client Design §3.7](./client.md#37-entry-operations)), and its accessible name or description also says that it is cut, since faintness alone does not reach assistive technology.
A disabled control uses the disabled attribute, so that it is both dimmed and not operable.

## 4. Input

### 4.1 Keyboard and Dragging

On a wide screen, every operation can be done with the keyboard, and every operation done by dragging can also be done with a single pointer without dragging (2.5.7, https://www.w3.org/TR/WCAG22/#dragging-movements).
Moving Entries has cut and paste, the resize handles take arrow keys, the list's column widths also have the context menu of their headings, and Shelves are reordered by "上へ移動" (Move up) and "下へ移動" (Move down) in their context menu as well as by dragging ([Client Design §3.6](./client.md#36-shelves-and-search)).
A new operation built on dragging comes with its alternative in the same change.

### 4.2 Enter and Text Composition

A text field that acts on Enter, such as adding a tag or an exclusion pattern, first cancels Enter's default and then does nothing while text composition is in progress (`isComposing` is true or `keyCode` is 229).
The Enter that confirms a conversion in an IME then only confirms the text, and the next Enter acts.
Without the guard, the unconfirmed reading would be added or committed in place of the converted words, and the owner types Japanese.
The rule is for handlers the client attaches to `keydown`; a dialog that sends on Enter through its form's submission, such as the name dialog, has no such handler.

### 4.3 Names and Icons

Every control has an accessible name (4.1.2, https://www.w3.org/TR/WCAG22/#name-role-value); a control that shows only an icon has an `aria-label`, and an icon beside visible text is hidden from assistive technology.
Icons come from Lucide, the set the UI parts use, and text characters such as `×` or `▶` are not used as icons, because their shape and size change with the font and some render as emoji.

### 4.4 Dialogs

A dialog moves focus into itself when it opens, keeps Tab inside, closes on Esc, and returns focus to the element that opened it.
The viewer, which is a modal `dialog`, follows the same rules.

## 5. Errors and Notifications

An error that concerns an input field is shown below that field and connected to it with `aria-describedby` (3.3.1, https://www.w3.org/TR/WCAG22/#error-identification).
This includes a reason the field's value cannot be sent: when a send button cannot be pressed because of what was typed, the text below the field says why (3.3.2, https://www.w3.org/TR/WCAG22/#labels-or-instructions). A field that is still empty, or a name not yet changed in a rename, needs no text, since the reason is in plain sight.
A rejection by the daemon that concerns the value, such as a name that already exists, is shown in the same place, with the dialog left open.

An error that concerns no field, such as a failed request, is shown as a toast that stays until the owner closes it, and has a close button.
Operations still running when the response arrives report their failures in the activity panel instead ([Client Design §3.7](./client.md#37-entry-operations)).
A notice of success closes by itself after the toast library's default time.

This split keeps an error where the owner can read it for as long as it matters, while a success, which needs no action, does not pile up.

## 6. Narrow Screens

### 6.1 Target Sizes

On a narrow screen, the targets of the main operations are at least 44 by 44 CSS px (the measure of 2.5.5, https://www.w3.org/TR/WCAG22/#target-size-enhanced): the buttons of the header and the toolbar, the viewer's buttons, and the rows of the tree and the list of Shelves in the drawer.
A secondary target placed among others, such as the remove button of a tag, may be smaller, but is at least 24 by 24 CSS px or keeps the spacing that 2.5.8 allows for a smaller target (https://www.w3.org/TR/WCAG22/#target-size-minimum).
A target may extend beyond its visible shape to reach these sizes.

Wide screens are used with a pointer, and their targets keep at least the 24 CSS px of 2.5.8.

### 6.2 Operations Left Out

A narrow screen does not explain the operations it leaves out ([Client Design §3.1](./client.md#31-web)) (§8.1 "Do Not Explain the Operations a Narrow Screen Leaves Out").

## 7. Text and Motion

### 7.1 Truncated Text

A name cut short with an ellipsis can be read in full: on hover through `title`, and by assistive technology through the element's text, which is not cut.
This holds for the names of tiles, list rows, the tree, the list of Shelves, and the info panel.

### 7.2 Language

`<html lang>` follows the language the interface is shown in ([Client Design §3.11](./client.md#311-languages)) (3.1.1, https://www.w3.org/TR/WCAG22/#language-of-page).

### 7.3 Reduced Motion

When the OS asks for reduced motion (`prefers-reduced-motion: reduce`), the opening and closing animations of dialogs, menus, and sheets are not played, and scrolling that the client starts, such as centering the gallery strip, jumps instead of gliding (2.3.3, https://www.w3.org/TR/WCAG22/#animation-from-interactions).
The flipbook of a video tile ([Client Design §3.3](./client.md#33-flipbook-playback)) still plays on hover (§8.1 "Keep the Flipbook Under Reduced Motion").

## 8. Design Decisions

### 8.1 Decided

#### Take Measures from WCAG 2.2 Without Claiming Conformance

**Decision**
Each rule takes its number from the WCAG 2.2 success criterion that bears on it, and the web client claims no conformance level.

**Reason**
The success criteria are a published standard with fixed numbers, so the reason of a rule stays valid while checklists built on them change.
The rules cover only what applies to every screen; a conformance claim would also bind matters outside them, such as captions for videos.

**Rejected alternative 1**
Aiming at conformance to WCAG 2.2 level AA for the whole web client.
It binds criteria that this document does not cover, so we rejected it.

**Rejected alternative 2**
Using the UI/UX checklist of an AI skill (ui-ux-pro-max) as the measure.
It is a secondary source whose items change between versions, so we rejected it.

#### Mark Selection with a Check Mark and a Frame

**Decision**
A selected tile shows a check mark in a corner and a `primary` frame, and a selected row a check mark and a background color (§3.2).

**Reason**
The web client is where the owner classifies many Entries with the keyboard ([design.md §11.1](../design.md#organize-on-the-web-client-and-view-on-the-phone)), so which Entries are selected must be seen at a glance.
A thumbnail covers most of a tile, so a background color alone shows only in the strip around the name.
A check mark does not depend on color and is the mark photo apps use for the same purpose.

**Rejected alternative 1**
A frame alone, with the focus ring around it.
A frame and a ring next to each other are hard to tell apart, so we rejected it.

**Rejected alternative 2**
A translucent `primary` tint over the thumbnail with a frame.
It changes the colors of the photos being judged, so we rejected it.

#### Give Every Drag a Single-Pointer Alternative, Including the Shelf Reorder

**Decision**
Every operation done by dragging can also be done without dragging (§4.1), and Shelves get "上へ移動" and "下へ移動" in their context menu.

**Reason**
A rule that starts with an exception loses its weight, and the Shelf reorder needs only two menu items in a context menu that already exists.

**Rejected alternative**
Keeping the Shelf reorder as dragging only, as an exception because it is rare.
The reorder would stay out of reach from the keyboard, so we rejected it.

#### Keep Error Toasts Until Closed, and Show Field Errors Below the Field

**Decision**
An error of a field is shown below the field, an error of no field is a toast that stays until closed, and a success closes by itself (§5).

**Reason**
An error needs the owner to read it, and a toast that closes after a few seconds can go unread, while a failure with several Entries takes time to read.
Keeping toasts for these errors fixes that without changing where the screens report them.

**Rejected alternative 1**
Not using toasts for errors at all: field errors below the field, failed operations in the activity panel, failed loads where the content would be.
It makes the place of every error consistent, but changes the 26 places that show an error toast and widens the role of the activity panel, so we rejected it for now.

**Rejected alternative 2**
Keeping error toasts on a longer timer, such as 10 seconds.
An error can still close before it is read, so we rejected it.

#### Use 44 CSS px for the Main Targets of a Narrow Screen and 24 for Secondary Ones

**Decision**
On a narrow screen, the main targets are at least 44 by 44 CSS px, and secondary targets among others at least 24 by 24 CSS px or spaced as 2.5.8 allows (§6.1).

**Reason**
A narrow screen is where the owner views on a phone with a finger, so the frequent targets need the size a finger hits reliably.
Making a tag's remove button 44 CSS px would break the row of tags, and 2.5.8 accepts a smaller target with enough space around it.

**Rejected alternative 1**
24 by 24 CSS px everywhere.
The present targets nearly meet it, but they are easy to miss with a finger, so we rejected it.

**Rejected alternative 2**
44 by 44 CSS px everywhere.
Rows of small parts such as tags would not fit, so we rejected it.

#### Do Not Explain the Operations a Narrow Screen Leaves Out

**Decision**
A narrow screen leaves out the operations that change Entries without saying where they are (§6.2).

**Reason**
Pxna has one owner, who knows that the narrow screen is for viewing ([Client Design §5.1](./client.md#the-web-client-targets-desktops-and-provides-browsing-on-narrow-screens)).
A sentence about missing operations would take space from the content on a small screen and tell the owner nothing new.
If Pxna gains other users, who would not know the split, this decision is reconsidered.

**Rejected alternative**
A line in the narrow settings menu or the drawer saying that operations on files are on a wide screen.
It serves a reader who does not know the design, whom Pxna does not have, so we rejected it.

#### Keep the Flipbook Under Reduced Motion

**Decision**
The flipbook of a video tile plays on hover even when the OS asks for reduced motion (§7.3).

**Reason**
The flipbook shows frames of the video's content when the owner points at it, as playing the video would, and stops when the pointer leaves; it is not movement added to the interface.
Reduced motion turns off the interface's own movement, such as dialogs zooming in, which carries no content.

### 8.2 Deferred

There are no deferred items.

## 9. Current State and Remaining Work

### 9.1 Current Code

A selected tile or list row shows the check mark of [SelectionCheck.tsx](../../ui-web/src/components/SelectionCheck.tsx), and a selected tile its frame in `primary`; the focus ring of tiles is an outline 4 CSS px outside the tile, beyond that frame, the light `--ring` and the browser's own focus outline in [index.css](../../ui-web/src/index.css) reach 3:1, and a cut tile or row says that it is cut in its text for assistive technology.
Controls that show only an icon have names, the viewer's modal `dialog` and the dialogs of shadcn/ui manage focus as §4.4 says, `<html lang>` follows the interface language in [i18n/index.ts](../../ui-web/src/i18n/index.ts), the tag field of the info panel and the exclusion pattern fields of the conditions panel wait for composition through `isComposing` in [composition.ts](../../ui-web/src/library/composition.ts), Shelves are reordered from their context menu as well as by dragging, and the gallery strip's scrolling respects reduced motion.
The name dialogs show below the field why a name cannot be sent and the daemon's rejection of a name, and every error toast goes through `toastError` in [notify.ts](../../ui-web/src/library/notify.ts), which keeps it until it is closed and gives it a close button (§5).

### 9.2 Roadmap

The order is provisional.
Only the dependencies must be respected.

| No. | Content | Dependencies assumed |
| --- | --- | --- |
| U1 | Bring the narrow screen's main targets to 44 CSS px: the header and toolbar buttons (now 32 CSS px), the viewer's buttons such as those of its header (now 28 CSS px), and the rows of the tree and the list of Shelves (now 32 CSS px) (§6.1) | None |
| U2 | Give truncated names in the tree and the list of Shelves their full text through `title` (§7.1) | None |
| U3 | Replace the text characters used as icons (`‹`, `›`, `×`, `▶`, `▾`, `▸`) with Lucide icons (§4.3) | None |
| U4 | Stop the opening and closing animations of dialogs, menus, and sheets under reduced motion (§7.3) | None |

U1 to U4 are what remains of M39 of [design.md §12.2](../design.md#122-roadmap); its other part, C23 of [Client Design §6.2](./client.md#62-roadmap), is complete.

For confirmed defects, see [issues.md](../issues.md).
