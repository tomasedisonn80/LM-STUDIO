# Lemon Studio inside another DAW

Lemon Studio can play as an instrument in another program, as FL Studio does. The VST3 and CLAP plugins it installs for
other DAWs include two for this:

- **Lemon Studio**: the whole mix on one stereo output.
- **Lemon Studio Multi**: 16 stereo outputs. A mixer track's output menu lists them as Lemon 1 to Lemon 16.

The plugin starts the Lemon Studio that is installed on the computer (the one started last, where there are several), so
Lemon Studio has to be installed and to have been opened once.

## Using it

1. Add **Lemon Studio** to an instrument track in the other program.
2. Click **OPEN** in its panel. Closing Lemon Studio's window only hides it: the project goes on playing.
3. Work as usual. The other program's song keeps the Lemon Studio project; there is no need to save it to a file.

Lemon Studio starts, stops, loops and moves with the other program and takes its tempo. To keep the project's own tempo,
turn off **Settings > Audio > Slave tempo**.

| In the panel | |
|---|---|
| **Time offset** | Moves the project by whole bars against the other song: ahead (+) or later (-) |
| **MIDI notes play** | Notes from the other program play the channel with their MIDI channel's number (1 to 16), or the selected channel |

## Limits

- No Audio Units version, so it doesn't show up in Logic Pro or GarageBand. FL Studio has one.
- Notes from the other program start up to one tick of the project late (about 5 ms at 120 BPM).
- Notes that go to channels by MIDI channel are played, not recorded.
- Samples stay in their own files, as with any project: only the project is in the other program's song.
- Tried on Linux in Ardour 8.4 (both versions) and Carla 2.5, and in Lemon Studio's own plugin host. Not yet tried in a DAW
  on Windows or macOS.

## How it works

The plugin is small ([`plugins/lemon-studio`](../plugins/lemon-studio)). It starts `lemonstudio --as-plugin` and passes it
each block's position, tempo and notes ([`os_bridge::studio`](../crates/os-bridge/src/studio.rs)). Lemon Studio renders the
block there and then, following the position it was given ([`transport::host`](../crates/os-session/src/transport/host.rs)).
Set `LEMONSTUDIO_PROGRAM` to make the plugin start another build.

The timing is tested by `cargo test -p os-session --test as_plugin`. `crates/os-session/tests/lemon_studio_plugin.rs` loads
the built plugin as another program would; its first lines say how to run it.
