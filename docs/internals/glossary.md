# ManyProxy

ManyProxy stores proxy configurations and serves each one on its own local
address and port, so that apps which only speak SOCKS or HTTP can use them.
This glossary fixes the words used to talk and write about that model. Each
term names one concept. The words under _Avoid_ are other names the code and
the docs have used for the same thing, or near-misses that mean something
else here; they are not to be used for it.

## The library

**Config**:
One stored proxy configuration: what to connect with, and the **endpoint**
it is served on. A config has exactly one **group** and may belong to a
**subscription**, to a **preset**, or to neither.
_Avoid_: row (code only), profile, node, entry

**Library**:
Every **config** there is, in one table. The library is the home view.
_Avoid_: pool, collection, store (code only)

**Group**:
A named, free-text folder of **configs**. Groups are not separate records: a
group exists because **configs** name it.
_Avoid_: category, tag, section

**Ungrouped**:
The **configs** in the library's default group. The name is reserved, so
no **group** may be called that.
_Avoid_: default (in user-facing copy), none

**Endpoint**:
The address and port a **config** is served on. It is written `:port` on the
**default bind** and `address:port` on any other, with IPv6 addresses in
brackets.
_Avoid_: bind (code only), listener, address (alone), port (alone)

**Default bind**:
`127.0.0.1`, the address every **config** has unless the **user** changes it.
An **endpoint** on it is reachable only from this machine.
_Avoid_: localhost, loopback (code only), local

**Custom endpoint**:
An **endpoint** whose address or port the **user** has changed. It is part of
the **overlay** and is kept through a **refresh**.
_Avoid_: manual bind, edited port

**LAN-exposed**:
A **config** whose **endpoint** is bound to an address other than loopback,
so other machines can use it. Saving or starting one asks the **user** first,
naming the **config** and the address.
_Avoid_: public, global, WAN, exposed (alone)

**Selection**:
The **configs** the **user** has selected right now. There is one selection,
and every bulk action acts on it.
_Avoid_: checked set, marked, highlighted

**Scope**:
What the library is narrowed to: all **configs**, one **group**,
**Ungrouped**, or one **subscription**. Changing the scope clears the
**selection**.
_Avoid_: filter (alone), view, tab

**Filter**:
A narrowing within the **scope**, by search text, status, protocol or
**endpoint** properties. Filters last for the session only.
_Avoid_: scope, query, search (alone)

## Serving

**Serving**:
A **config** that is started right now: an **engine** is running and bound to
its **endpoint**, carrying traffic. Stopping ends serving.
_Avoid_: running (code only), active, connected, started (alone)

**Session**:
Everything that is **serving** now, and the totals counted since it began. A
session leaves nothing behind on the machine when it ends.
_Avoid_: runtime, instance, state (alone)

**Engine**:
The program ManyProxy starts to carry a **config**'s traffic. ManyProxy never
contains an engine: it starts one, gives it the **configs** to serve, and
stops it.
_Avoid_: backend (code only), proxy process, vpn

**Core**:
A kind of **engine**, named by the program it comes from. The word names the
program's family; **engine** names the running process.
_Avoid_: sidecar (code only), binary, executable (alone)

**Extra core**:
An **engine** the **user** supplies, of a kind ManyProxy does not ship. A
config of the extra-core kind names the program and its settings itself.
_Avoid_: custom core, external core, user core

**Hand-off**:
What an **extra core** config gets: ManyProxy starts the named program with
the **user**'s own settings instead of writing a **config** for its own
**core**. It checks that a program and settings are named, and no more: what
the program is told to do stays the **user**'s.
_Avoid_: passthrough, custom mode, external mode

**Shard**:
One **engine** process and the **configs** it is **serving**. ManyProxy runs
one shard for its own **core** and one shard per **extra core**.
_Avoid_: slot, worker, instance

**Port conflict**:
Two **configs** that would be **serving** on the same address and port. It is
refused before anything starts, naming both **configs**.
_Avoid_: collision, duplicate port

**Crash**:
A **shard** whose **engine** ended without being stopped. A crashed shard
stops **serving** its **configs** and is reported, naming them.
_Avoid_: failure (alone), exit, died

**Auto-restart**:
The setting that restarts a **crashed** **shard** after a bounded number of
tries. It is on by default.
_Avoid_: watchdog, respawn, keepalive

**Reap**:
Closing **engine** processes left over from an earlier run that did not end
cleanly, when ManyProxy starts.
_Avoid_: cleanup, sweep, kill

**No system mutation**:
The promise that ManyProxy changes nothing outside its own folder and **data
file**: no system proxy, no virtual network interface, no DNS settings, no
routing rules, no elevation.
_Avoid_: local-only (alone), zero mutation, side-effect free

## Chains

**Chain**:
A **config** whose traffic passes through two or more proxies in order before
it reaches its destination. A chain is one **config** with one **endpoint**.
_Avoid_: route, multi-hop (alone), detour (code only)

**Hop**:
One proxy in a **chain**, at one position in its order. A hop either refers
to another **config** or is written inline in the **chain**.
_Avoid_: leg, step, node (alone), link

**Flat**:
Describes **chains**: a **hop** can never itself be a **chain**, so a chain's
hops are always single proxies.
_Avoid_: no nesting, single level

**Hop rule**:
Where a **config** may be placed in a **chain**: at any position, only as the
last **hop**, only as the single hop, or never. The editor offers only what
the engine will accept, so a chain that can be built can be started.
_Avoid_: hop slot, hop kind (code only), position rule

**Egress-only**:
A **config** that can only be the last **hop** of a **chain**, because it
carries traffic out to the internet but cannot itself be reached through
another proxy.
_Avoid_: exit (alone), terminal

## Protocols

**Protocol**:
How a **config** talks to its proxy: VLESS, VMess, Trojan and the rest. A
config has exactly one, and some have aliases that mean the same protocol.
_Avoid_: type (alone), scheme, transport

**Transport**:
How a protocol's traffic is carried between the **user** and the proxy: a
plain connection, WebSocket, gRPC and the rest. A transport belongs to a
protocol and is not a protocol.
_Avoid_: network (code only), mode, carrier

**Servable**:
A **protocol** that ManyProxy's **engine** can run, so that a **config** of
that protocol can be **serving**.
_Avoid_: supported (alone), working, available

**Importable but not servable**:
A **protocol** whose links ManyProxy can read and store, but that its
**engine** cannot run. Such a **config** sits in the library, marked, and
cannot be started.
_Avoid_: unsupported, disabled, read-only

## Health

**Probe**:
One measurement of a **serving** **config**: whether traffic passes through
it, and how long that took. It is taken through the **config**'s own
**endpoint**, so it tests the whole path and never depends on the protocol.
_Avoid_: test (alone), check, ping (alone), url-test (code only)

**Probe kind**:
What a **probe** measures: a URL test, a TCP ping, or a speed test.
_Avoid_: mode, method, type

**Verdict**:
The outcome of a **probe**: **live**, **dead**, or **unknown**.
_Avoid_: result (alone), status (alone), state (alone)

**Live**:
A **config** whose last **probe** passed. Shown with its latency.
_Avoid_: healthy, up, ok, working

**Dead**:
A **config** whose last **probe** failed.
_Avoid_: down, failed, unhealthy, broken

**Unknown**:
A **config** that has no **probe** result. Shown empty, never as **dead**.
_Avoid_: untested, pending, idle

**Cause**:
Why a **config** is **dead**, in three kinds: DNS, local, or egress. It tells
the **user** whether to look at name resolution, at this machine, or at the
proxy.
_Avoid_: reason (alone), error class

**Health**:
The **probe** history of a **config**: its **verdict**, its latency over
time, and its **cause** when it is **dead**.
_Avoid_: state (alone), status (alone), score

**Traffic**:
The bytes sent and received through a **config** while it is **serving**,
counted per **config** and for the whole **session**.
_Avoid_: usage (alone), bandwidth, data

**Connection**:
One open transfer through a **serving** **config** to one destination.
Connections can be watched while they are open.
_Avoid_: stream, flow, session (alone)

**Log**:
The output an **engine** writes while running, kept per **config**.
_Avoid_: stderr, output (alone), trace

## Adding configs

**Share link**:
A proxy written as one URL, such as `vless://…`, meant to be pasted or
opened. A share link becomes one **config**.
_Avoid_: URI (alone), subscription link, link (alone)

**Import**:
Turning pasted text, a file, or several files into **configs**. Each item
either becomes a **config** or is reported as a **failure**; one bad item
never stops the rest.
_Avoid_: add (alone), parse, load

**Failure**:
One item an **import** could not turn into a **config**, with its position,
a label and the reason.
_Avoid_: error (alone), rejection, skip

**Identity**:
What makes an item the same as a **config** that already exists: its
protocol, server, port and credentials. The name is not part of it.
_Avoid_: key (alone), fingerprint, hash

**Duplicate**:
An item whose **identity** matches a **config** already in the library. It
is counted and not added.
_Avoid_: dupe, copy, repeat

**Preset**:
A ready-made set of **configs**, or of routing rules, that ships with
ManyProxy and can be added to the library.
_Avoid_: template, sample, default set

**Routing preset**:
A **preset** made of routing rules. It can be locked, which stops its rules
being edited.
_Avoid_: rule set, ruleset (alone), policy

## Subscriptions

**Subscription**:
A remote list of proxies that ManyProxy fetches and turns into **configs**.
Every **member** belongs to the subscription's **group**.
_Avoid_: source URL, feed, remote

**Member**:
A **config** that came from a **subscription**.
_Avoid_: child, item (alone)

**Owned**:
Describes a **member** that its **subscription** still manages. A
**refresh** updates and removes **owned** configs only.
_Avoid_: managed, tracked, linked

**Overlay**:
The parts of a **config** the **user** owns, which a **refresh** never
changes: its name, its **custom endpoint**, and its **auto-start** flag.
_Avoid_: user edits, local changes

**Refresh**:
Fetching a **subscription** again and bringing its **members** in line with
it. A refresh adds new proxies, updates changed ones, and removes the ones
the source dropped, never touching an **overlay**.
_Avoid_: update (alone), sync, pull

**Last good**:
The result of the most recent **refresh** that succeeded. A refresh that
fails keeps the **last good** configs in place.
_Avoid_: cached, previous, fallback

**In use**:
A **config** that is **serving** right now. A **refresh** never removes a
config that is in use; it stays until it is stopped.
_Avoid_: busy, protected, pinned

**Detached**:
A **member** whose **subscription** was deleted. The **config** stays in the
library, no longer **owned**, and may be claimed by a later **subscription**.
_Avoid_: orphan, freed, released

**Tombstone**:
The remembered **identity** of a **member** the **user** deleted, so a later
**refresh** does not add it again.
_Avoid_: blocklist, deleted list

**Quota**:
The provider's usage allowance for a **subscription**: used, total, and when
it expires. ManyProxy reports it and never changes it.
_Avoid_: limit (alone), cap, plan

## Secrecy

**Secret**:
A value that must not be shown or stored as plain text: credentials, keys,
and the URL of a **subscription**. A secret is **redacted** when shown and
**sealed** when stored.
_Avoid_: credential (alone), sensitive, private key (alone)

**Seal**:
Protecting a **secret** so that only the same **user** account on the same
machine can read it back.
_Avoid_: encrypt (alone), lock, protect (alone)

**Redacted**:
Shown with a **secret**'s value removed, so that a name or a message can be
shown safely.
_Avoid_: masked, hidden, censored

**Export**:
A file the **user** writes the whole library to, so it can be moved or
brought back. An export holds **secrets** in plain text, and says so before
it is written.
_Avoid_: backup (alone), dump, save (alone)

**Restore**:
Bringing an exported file back into the library.
_Avoid_: import (alone), load, open (alone)

## Starting up

**Intake**:
What ManyProxy does with a link or a file it is opened with. The contents are
**imported**; a bare web address asks the **user** whether it is a proxy or a
**subscription**.
_Avoid_: open-with (code only), launch argument, deep link

**Single instance**:
The rule that a second launch hands its **intake** to the ManyProxy already
running and exits, instead of opening a second library.
_Avoid_: singleton, one window, lock

**Auto-start**:
The per-**config** flag behind the `Start with ManyProxy` switch. Starting a
config turns it on and stopping turns it off, so it records that the **user**
wants the config started.
_Avoid_: enabled (code only), pinned, always on

**Restore running**:
The app-wide setting that brings back the **configs** that were **serving**
when ManyProxy last closed. It is off by default.
_Avoid_: resume, restore session, relaunch

**Autostart**:
Starting ManyProxy itself when the **user** signs in to the machine.
_Avoid_: startup (alone), boot, launch at login

**Data file**:
The one file ManyProxy keeps the library, the **subscriptions** and the
settings in. It belongs to the **user** and lives beside the app.
_Avoid_: database (alone), store (code only), library file

**Quarantine**:
Setting a damaged **data file** aside under a new name, instead of opening
or deleting it, so the **user** can recover it.
_Avoid_: corrupt file, isolation, backup (alone)

## Who

The words **you**, **me**, **us**, **user** and **project** are defined in
`AGENTS.md`, and have that meaning everywhere.
