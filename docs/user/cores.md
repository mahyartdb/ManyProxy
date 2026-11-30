# Engines ManyProxy runs

ManyProxy does not include a proxy engine of its own. It starts executables
and gives each one configs to serve. The release ZIP ships three of them, so
a fresh download runs every config it can import without any setup.

## What ships in the ZIP

- **sing-box** (`sing-box.exe`) - stock sing-box 1.14.2. It serves the plain
  protocols: vless, vmess, trojan, shadowsocks, hysteria, tuic, socks, http,
  anytls, naive and more.
- **sing-box-awg** (`sing-box-awg.exe`) - `Leadaxe/sing-box-lx` v1.14.3-lx.21,
  a sing-box fork with AmneziaWG support. Only AmneziaWG, Noise and XHTTP
  rows need it.
- **xray** (`xray.exe`) - Xray-core 26.3.27. Only rows that need Xray's own
  features need it.

They sit beside `manyproxy.exe` in the folder you unzipped. Keep them there.

## An engine of your own

You can also serve a config through an executable ManyProxy does not ship.
Add a config of the `extra-core` kind, name the executable, and give it its
own config. Several such configs can serve at once, each on its own. The
executable must be in the app folder, and you refer to it by its plain file
name: a path is refused.

## If an engine is missing

ManyProxy reads engines from its own folder only. It never searches `PATH`,
and it never downloads an executable.

Starting a config whose engine is missing fails with a message that names
the configs affected, the file it expected, and the folder it looked in. The
Settings dialog lists each engine as `ready` or `not found`.

## Replacing an engine

You can replace a shipped engine by overwriting its file with a build of the
same program. Keep the file name: ManyProxy looks for `sing-box.exe`,
`sing-box-awg.exe` and `xray.exe` by those exact names.
