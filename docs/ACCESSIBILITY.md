# Accessibility

What was checked in the app, and how. The checks were made by reading the code of every screen (P2-05). **Nobody has used the app with VoiceOver on a real Mac yet**, see [what is missing](#not-checked-yet).

## Every screen

| Topic | What Undust does |
|---|---|
| Buttons with only an icon | Have a name and a tooltip. Those in a row say which item they are about: "Reveal model.gguf in Finder" |
| Checkboxes without a visible text | Say what they select |
| Rows that open and close | Say "Expanded" or "Collapsed", and what a click does |
| Titles of cards and groups | Are headings, so VoiceOver can jump between them |
| Results that appear elsewhere on the screen | Are announced: the end of a scan, and how a cleanup, a restore, an uninstall or Free Up Memory went |
| Pictures that only decorate | Are hidden from VoiceOver |
| Colors | Never carry a meaning alone. There is always a word or a symbol next to them |
| Names chosen by other programs | Invisible characters are shown and spoken as "�", so nothing can pose as something else |

## Pictures of data

| Picture | In words |
|---|---|
| Sunburst (Space Lens) | The folder, its size, its three largest things with their share, and how many more there are. The list next to it has everything |
| Curves (menu bar and its screen) | The lowest and the highest value of the last 5 minutes, next to the current one |
| Bar of the memory | Hidden. The legend below has every value |
| Bars of the CPU cores | One value for each core |
| Ring of a scan | What is happening, and the percentage |

## System settings

| Setting | What changes |
|---|---|
| Reduce transparency | Cards are solid with an edge, instead of glass |
| Increase contrast | Cards get a clear edge |
| Reduce motion | The ring of a scan jumps instead of gliding. It is the only animation of Undust's own |
| Text size | All text uses the text styles of macOS. The large round button and the ring grow with them. Texts wrap, except for names and paths, which are shortened in the middle and are complete in the tooltip and for VoiceOver |

## Contrast

Calculated for the dark appearance, the only one Undust has. [WCAG AA](https://www.w3.org/TR/WCAG22/#contrast-minimum) wants 4.5 for text and 3 for symbols.

| | on the window (12 % white) | on a solid card (15 % white) |
|---|---|---|
| Text | 12.3 | 11.3 |
| Secondary text | 5.9 | 5.6 |
| Secondary text of something faded, such as an undone cleanup | 5.0 | 4.8 |

What was too low and is fixed: badges had blue, red or purple text on their own color (2.6 to 3.9) and have normal text now, titles of findings had red text, faded rows were at 3.0, and the arrows between folders at 2.3. Glass depends on what is behind it, so it has no fixed number. "Reduce transparency" does.

## Keyboard

- Every action is in a button, a menu, a list or a checkbox. Buttons and checkboxes need "Keyboard navigation" in System Settings > Keyboard, as in every app.
- ⌘1 to ⌘0 go to the screens, ⌘R scans, ⌘, opens the settings with the schedule, Return does the main thing of a screen, and Escape cancels.
- Return never confirms something that Undust cannot judge, such as moving a folder from Space Lens, and nothing that cannot be undone.
- Space Lens: the arrow keys choose in the list, Return opens a folder, ⌘↑ goes up, and ⌘⌫ asks to move something to the Trash. Everything a click on the sunburst does is there too.
- The order of the focus is the order on the screen. No screen changes it.

## Not checked yet

- VoiceOver, Full Keyboard Access and Voice Control on a real Mac, and Apple's Accessibility Inspector.
- The panel of the menu bar with VoiceOver. macOS gives such panels the focus in its own way.
- Contrast on glass over a bright desktop picture.
