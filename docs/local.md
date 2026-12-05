# Talk to your rabbit at home

Your rabbit lives on your Wi-Fi. Whatever clapier it calls home to (your
own, or a hosted one like [clapier.synthe.se](https://clapier.synthe.se)),
it also listens on your network, to you. A few lines of any language are
enough to make it do something clapier does not: show tomorrow's
electricity tariff on its ears, turn red when the build fails, dance
when the washing machine is done.

Nothing here goes through clapier, and nothing needs an account: your
program and your rabbit talk to each other on your network.

- [Find your rabbit](#find-your-rabbit)
- [Give it an order](#give-it-an-order)
- [The verbs](#the-verbs)
- [Read its state](#read-its-state)
- [Listen to it](#listen-to-it)
- [An example: tomorrow's colour on its ears](#an-example-tomorrows-colour-on-its-ears)
- [What to know before you build on it](#what-to-know-before-you-build-on-it)

## Find your rabbit

Every two seconds a rabbit says who it is to the whole network, on UDP
port 9999:

```
garenne 0.20.0 up=5352s link=4 mac=0019db9c2815
```

The address that line comes from is your rabbit's. To see it:

```python
# find.py: python3 find.py
import socket

s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
s.bind(("", 9999))
seen = set()
while True:
    line, (ip, _) = s.recvfrom(2048)
    if ip not in seen and line.startswith(b"garenne "):
        seen.add(ip)
        print(ip, line.decode())
```

The `mac=` at the end is the one written under the rabbit, and the one
its tile shows in clapier's web app. Your router's list of devices shows
the same address; give the rabbit a fixed one there (a DHCP reservation),
so that your programs keep finding it.

With clapier's sources at hand, `just listen` prints the same lines
with the time, and `just ctl --ip 192.168.1.155 ping` sends an order.

## Give it an order

An order is one UDP datagram to the rabbit's port **9998**: the five
characters `grn1 ` (with the space), then a verb. The rabbit answers
with one datagram, to the port the order came from.

From a terminal:

```sh
echo -n 'grn1 ping' | nc -u -w1 192.168.1.155 9998
# ok garenne 0.20.0 up=5366s link=4
```

In Python:

```python
import socket

def rabbit(ip: str, order: str, wait: float = 2.0) -> str:
    """One order to a rabbit; its answer, or '' if it said nothing."""
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.settimeout(wait)
    s.sendto(b"grn1 " + order.encode(), (ip, 9998))
    try:
        return s.recvfrom(4096)[0].decode(errors="replace")
    except socket.timeout:
        return ""

print(rabbit("192.168.1.155", "ping"))
print(rabbit("192.168.1.155", "led 2 00ff00"))   # its belly, green
print(rabbit("192.168.1.155", "ears 0 8"))       # one ear up, one level
```

In JavaScript (Node or Bun):

```js
import dgram from 'node:dgram';

export function rabbit(ip, order, wait = 2000) {
  return new Promise((resolve) => {
    const s = dgram.createSocket('udp4');
    const end = (text) => { clearTimeout(timer); s.close(); resolve(text); };
    const timer = setTimeout(() => end(''), wait);
    s.once('message', (m) => end(m.toString()));
    s.send(`grn1 ${order}`, 9998, ip);
  });
}

console.log(await rabbit('192.168.1.155', 'ping'));
```

An answer starts with `ok` when the order was taken, with `err` when it
was not. UDP promises nothing: on a busy Wi-Fi an order or its answer
can be lost. Send it again if nothing came back; every verb below can
be repeated without harm. Leave about a third of a second between two
orders, so that the rabbit takes them as two.

## The verbs

What a program at home is likely to want:

| Order | What the rabbit does | It answers |
|---|---|---|
| `ping` | nothing | `ok garenne 0.20.0 up=5366s link=4` |
| `led N RRGGBB` | lights one LED in a steady colour: `0` its nose, `1` `2` `3` its belly from left to right, `4` under its base | `ok led` |
| `color RRGGBB` | changes the colour it breathes in | `ok` |
| `ears L R` | moves both ears: `0` up, then around the turn to `16`; `-` leaves one where it is (`ears - 4`) | `ok ears moving` |
| `dance` | its salute | `ok dancing` |
| `chor /vl/config/chor/taichi.chor` | fetches a choreography from its clapier and dances it | `ok fetching chor` |
| `play /vl/sound/hello.mp3` | plays an MP3 its clapier has, as it downloads | `ok streaming` |
| `stop` | stops the sound | `ok stopped` |
| `vol N` | its volume, as an attenuation: `40` loudest, `254` near silence | `ok vol` |
| `status` | nothing | its state, line by line (below) |
| `lapin` | nothing | which firmware runs, and what its Wi-Fi link runs on |
| `line` | nothing | its line to its clapier: up or not, in TLS or not, to which server |
| `reboot` | restarts | `ok rebooting` |

`led` and `color` take exactly six hexadecimal digits. A LED set by
`led` keeps its colour until the next `led` or a restart; the nose and
the base are also what the rabbit breathes with, so the belly (`1`,
`2`, `3`) is the place for a colour that should stay.

**Sounds and choreographies come from the rabbit's clapier**, not from
your program: `play` and `chor` take a path, and the rabbit fetches it
from the server it calls home to. Add the MP3 in the web app first (its
tile, "Sound", "Add an MP3"): the list there shows it, and its path is
`/vl/sound/<its name>.mp3`. The choreographies the web app lists are
under `/vl/config/chor/` or `/vl/chor/`.

The port takes more verbs, which the web app uses to look after the
rabbit: `conf`, `heap`, `reassoc`, `fetch`, `log 0|1`, `bench`,
`fwcheck` and `fw` (check, then write, a firmware image its clapier
serves), `server` (move it to another clapier), `claim`, `unpair`,
`talk`. The [README](../README.md#the-rabbit-remote) says what each
does. Leave `server`, `fw` and `unpair` to the web app unless you know
what you are doing: they change where the rabbit lives, what it runs,
and whether its clapier still knows it.

## Read its state

Two ways, the same lines. Over HTTP, on the rabbit itself:

```sh
curl http://192.168.1.155/status
```

or with the `status` order. One `name=value` a line:

```
garenne=0.20.0
firmware=lapin0.2
uptime_s=5366
link=4
rssi=-3
ip=192.168.1.155
mac=0019db9c2815
ears=0,0
button=4
audio=idle
choreo=idle
server=clapier.synthe.se
…
```

`ears=L,R` is where its ears are (0 to 16, as `ears` takes them),
`audio` and `choreo` are `idle` or say what is playing, `button` counts
the presses since it started, `link=4` is a Wi-Fi link that is up.

```python
def state(ip: str) -> dict[str, str]:
    lines = rabbit(ip, "status").splitlines()
    return dict(line.split("=", 1) for line in lines if "=" in line)

print(state("192.168.1.155")["ears"])   # 0,8
```

## Listen to it

The rabbit also says what happens to it, on the same UDP port 9999 as
its two-second pulse, one line a datagram:

| It says | When |
|---|---|
| `button: click` | someone pressed its head once |
| `button: double, fetching motd` | twice |
| `ear touched: 0` | someone moved an ear by hand (`0` or `1`) |
| `ear 0 at 6` | that ear has come to rest, at position 6 |
| `audio: streaming /vl/…`, `audio: done` | a sound starts, ends |
| `chor: 12 steps` | a choreography starts |

So a rabbit is also a button and two dials for your home:

```python
# press.py: do something when the rabbit's head is pressed
import socket

RABBIT = "192.168.1.155"
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
s.bind(("", 9999))
while True:
    line, (ip, _) = s.recvfrom(2048)
    if ip == RABBIT and line == b"button: click":
        print("pressed")   # switch a lamp, start the coffee…
```

A press also does what the rabbit does with it by itself (a click
turns its breathing white; a hold of a second records a voice for its
partner when it has one; a long hold restarts it). Your program hears
it as well, it does not replace it.

## An example: tomorrow's colour on its ears

In France, the Tempo electricity tariff has a colour for each day
(blue, white, red), known the evening before. A rabbit can wear it:
today's colour on its belly, tomorrow's on its ears (up for blue, level
for white, down for red). This is all it takes, run every hour by cron
or a systemd timer:

```python
#!/usr/bin/env python3
# tempo.py: today's Tempo colour on the belly, tomorrow's on the ears
import json, socket, time, urllib.request

RABBIT = "192.168.1.155"
LED = {1: "0000ff", 2: "ffffff", 3: "ff0000"}   # blue, white, red
EAR = {1: 0, 2: 4, 3: 8}                         # up, level, down

def rabbit(order: str) -> str:
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.settimeout(2)
    for _ in range(3):                           # UDP: say it again if unheard
        s.sendto(b"grn1 " + order.encode(), (RABBIT, 9998))
        try:
            return s.recvfrom(4096)[0].decode()
        except socket.timeout:
            pass
    return ""

def colour(day: str) -> int:
    url = f"https://www.api-couleur-tempo.fr/api/jourTempo/{day}"
    with urllib.request.urlopen(url, timeout=10) as r:
        return json.load(r)["codeJour"]          # 1 blue, 2 white, 3 red, 0 unknown

today = time.strftime("%Y-%m-%d")
tomorrow = time.strftime("%Y-%m-%d", time.localtime(time.time() + 86400))

if (c := colour(today)) in LED:
    rabbit(f"led 2 {LED[c]}")
    time.sleep(0.3)
if (c := colour(tomorrow)) in EAR:
    rabbit(f"ears {EAR[c]} {EAR[c]}")
```

The same shape serves anything with a state and a schedule: the
weather, a calendar, a build, a door sensor. Running it every hour, not
once a day, also brings the colours back after the rabbit restarted.

## What to know before you build on it

- **Your network only.** Ports 9998 and 9999 are for the network the
  rabbit is on. Do not forward them on your router: the five characters
  `grn1 ` say that an order is meant for a rabbit, they are not a
  password. Anyone on your Wi-Fi can give your rabbit an order, as they
  can press its head; `server` is the one that matters (it moves the
  rabbit to another clapier, and only to one that proves it serves a
  rabbit). On a network you share with strangers, think about it.
- **From a browser, no.** A web page cannot send UDP. Put a small
  program on a machine that is always on (a Raspberry Pi, a NAS, your
  home automation), and let pages talk to it.
- **One rabbit, one voice at a time.** An order that arrives while the
  rabbit is busy with another can be lost; a `play` asked while it
  records a voice answers `err busy: recording`.
- **It restarts sometimes** (an update, a power cut). What `led`,
  `color`, `ears` and `vol` set is not kept: a program that wants a
  state to hold sets it again from time to time.
- **The verbs can grow.** They are garenne's, the program the rabbit
  takes from its clapier at every start (`ping` says its version). The
  ones in the table above are meant to stay; an order a rabbit does not
  know answers `err unknown command`.
- **Home Assistant and friends.** Anything that can send a UDP datagram
  drives a rabbit: a shell command with `nc`, a Node-RED UDP node, a
  Python script.

The rabbit's own program is in [`garenne/`](../garenne) (`ctl.mtl` is
the table of verbs), and [`docs/line.md`](line.md) says how the same
verbs reach a rabbit through its clapier.
