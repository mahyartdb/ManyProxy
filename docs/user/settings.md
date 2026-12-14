# Settings

Open Settings from `Settings` at the bottom of the left nav, with `Ctrl+,`, or
from the command palette. It is a page, not a dialog: it stays open until you
choose another entry in the nav. A change is saved as you make it, so there is
no Save button.

The page has four sections: Appearance, Behaviour, Network and Shortcuts. To
find one setting, type in `Search settings` at the top. Only the settings
that match stay, and a section with none is hidden. If nothing matches, the
page says so.

## Appearance

- **Appearance.** `System` follows Windows, or choose `Light` or `Dark`.
- **Accent.** Seven colours. The accent tints what is selected, switches and
  the Start button. Green, amber and red keep their own colours: they show
  what is serving, what needs a look, and what has stopped.
- **Text size.** From 100% to 150%, in steps of 5%. It scales every word in
  the window, and rows grow so nothing overlaps.
- **Row density.** `Comfortable` gives each config two lines, its name over
  its group and protocol. `Compact` drops the second line and fits more
  configs on screen.

## Behaviour

- **Show tray icon.** Keeps a ManyProxy icon in the notification area. With
  it off, closing the window quits.
- **Close button.** With the tray icon on, choose whether closing the window
  keeps your endpoints serving and puts ManyProxy in the notification area,
  or stops everything and quits. With the tray icon off this choice is greyed
  out and the card says why: closing always quits.
- **Restore on launch.** Off by default. The switch only remembers that you
  want the configs that were serving when ManyProxy last closed to come back
  at launch. A config bound beyond this machine is not started by it: the
  engine asks before it starts any config that is not bound to loopback,
  at launch as at any other start.
- **Console keeps.** How many engine log lines the console holds, from 500 to
  50,000. Past it, the oldest line goes as a new one arrives. When you change
  it, only the newest lines up to the new number are kept.

## Network

- **Test URL.** The page a test fetches through a config. Leave it empty for
  the default. It has to start with `http://` or `https://`.
- **Test timeout.** How long one test waits for an answer, in seconds, from 1
  to 60. It has to be a whole number.

Press `Enter` in a field to save it. A value that breaks the rule stays in the
field, and the reason appears under it.

## Shortcuts and the command palette

Every command is listed in the `Shortcuts` section, and each one that has a
key shows it. The same list is in the command palette, which you open with
`Ctrl+K` or the palette button in the action bar. Start typing a command's
name and press `Enter` to run it. With configs selected, their commands come
first.

A command that needs a selected config is never greyed out. It says what it
needs under its name, and if you choose it with nothing selected, the status
line tells you what to select.

The `Shortcuts` section is drawn from the same table as the command palette,
so the two never disagree.
