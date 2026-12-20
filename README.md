# Octant

Most players overshoot in some directions and fall short in others. Octant
measures that and evens it out: each of the eight directions gets its own small
sensitivity correction. It works with **any mouse**, runs while you play, and
shows live figures about your aim.

It is an open take on the idea behind Corsair's PureVector, which only works
with Corsair's own mice. Octant is an independent project with its own method
and is not connected to Corsair or Aimlabs.

![Live page](docs/live.png)

*The pictures show example figures, not measurements of a real player.*

## Install

Linux only for now, with Wayland or X11. You need [Rust](https://rustup.rs).

```sh
git clone https://github.com/noa16-06/octant
cd octant
./install.sh
```

The installer asks for your password once, for a
[udev rule](packaging/70-octant.rules) that lets your user read mice and create
a virtual one. `./install.sh --uninstall` removes everything again.

## Use

1. Open **Octant**, press *Start Octant* and move your mouse so it is found.
2. Enter the DPI of your mouse under *Settings*.
3. Run the calibration. It takes about three minutes.
4. Run the **blind test**. Octant switches on and off at random without telling
   you and then says whether it really made you faster. If not, leave it off.

To run Octant only during a game, use this as the Steam launch option:

```
octantd play -- %command%
```

In Lutris, set `octantd play --` as the command prefix. To switch it on and off
in a game, bind `octantd toggle` to a key, or hold the left, right and middle
mouse buttons together for a second.

## How it works

```
your mouse  →  octantd scales each movement by its direction  →  virtual mouse  →  game
```

- **Measuring.** A flick is one fast movement followed by small corrections.
  Where the fast part lands, compared with the target, shows whether you went
  too far or too short in that direction.
- **Correcting.** A direction is only changed as far as it stands out from the
  normal variation between your flicks, and never by more than 15%. Your
  average sensitivity stays the same.
- **Fine-tuning.** While you play, Octant keeps adjusting in steps of about
  0.5%, up to about 5% from your calibration. You can switch this off.
- **Delay.** In a test with a simulated mouse, Octant typically added 0.02 ms
  per report. The *Settings* page shows the figure for your PC.

## Good to know

- **Anti-cheat:** Octant does not read or change the game. Still, the game sees
  a device named "Octant Virtual Mouse", and few games say whether that is
  allowed. A ban cannot be ruled out. Check the rules, and do not use Octant
  where it is forbidden.
- **Estimates in games:** Octant cannot see your target while you play. It takes
  the spot where you clicked as the target. Only the trainer knows better.
- **Returning to a spot:** if right and left have different corrections, moving
  your hand back to where it was does not bring the crosshair back exactly.
  Every correction by direction has this side effect.
- **Desktop pointer:** your desktop treats the virtual mouse as a new one, so
  set its pointer speed and acceleration again if it feels different.
- **If something goes wrong:** once `octantd` ends, even by a crash, your real
  mouse works as before.

## Project layout

| Folder | What |
|---|---|
| `crates/octant-core` | Direction maths, flick detection, tuning, trainer. No input or output, fully tested |
| `crates/octant-input` | Takes over the real mouse (evdev) and creates the virtual one (uinput) |
| `crates/octant-ipc` | Messages between the app and the service |
| `crates/octant-daemon` | `octantd`, the service that runs while you play |
| `crates/octant-ui` | `octant`, the app |
| `packaging` | udev rule, menu entry, icon |

```sh
cargo test
# Runs the real service with a made-up mouse; needs access to new input devices:
cargo test -p octant-daemon --test end_to_end -- --ignored
```

## License

[MIT](LICENSE)
