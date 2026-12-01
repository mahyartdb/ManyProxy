# The engine ManyProxy runs

ManyProxy does not contain a proxy engine. It starts one program and gives it
your configs to serve: **mihomo** (`mihomo.exe` on Windows). The release ZIP
ships it beside `manyproxy.exe`, so a fresh download runs every config it can
import without any setup.

## Keeping the engine

The engine is read from ManyProxy's own folder only. ManyProxy never searches
`PATH`, and it never downloads an executable.

If the file is missing, starting a config fails with a message that names the
configs affected, the file it expected, and the folder it looked in. The
Settings dialog lists the engine as `ready` or `not found`. To get it back,
take `mihomo.exe` from a fresh release ZIP, or from
[mihomo's releases](https://github.com/MetaCubeX/mihomo/releases), and put it
beside `manyproxy.exe`. You can replace a shipped engine with a newer build of
the same program; keep the file name.

## An engine of your own

You can also serve a config through an executable ManyProxy does not ship. Add
a config of the `extra-core` kind, name the executable, and give it its own
config. Several such configs can serve at once, each on its own. The
executable must be in the app folder, and you refer to it by its plain file
name: a path is refused.

## What changed in this version

ManyProxy used to ship three engines: sing-box, an AmneziaWG fork of it, and
Xray. One mihomo process now does the work of all three, and the engine files
in the ZIP go from about 81 MB to about 22 MB.

- Every protocol the three engines served is still served, and two more are:
  Mieru and TrustTunnel.
- Xray configs are served by mihomo as ordinary VLESS. The `xray` protocol is
  still a valid choice.
- Chains no longer use bridge ports, so a chain is one config with one
  endpoint and nothing reserved behind it.
- Routing presets can still be imported, edited and attached, but the engine
  does not apply their rules. Each config always uses its own connection. The
  presets are kept so they can be used again later.

## Upgrading from an earlier version

When ManyProxy starts after the upgrade it closes any sing-box, fork or Xray
process that the previous version left running. You can delete those three
executables; ManyProxy no longer uses them.

## Reserved ports

Two port ranges are still reserved and cannot be assigned to a config:
11801 to 11999 and 18501 to 18999. They were set aside for the old engines'
own use. The current engine does not need them.
