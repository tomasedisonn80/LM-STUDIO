# The assistant

**Tools > Assistant...** takes requests in plain English: "set the tempo to 128, then put the kick on every beat". Every
change is shown first and made only when you press Apply. An applied request is one Undo step.

It reads set phrases. It is not a language model, it works offline, and it sends nothing anywhere. When it does not
understand, it says so and lists examples. The phrases are English whatever language the interface is in.

| About | For example |
|---|---|
| Tempo and playback | set the tempo to 128; faster by 5 BPM; play; stop |
| Windows | open the mixer |
| Channels | add 3x Osc; rename the clap to Snap; mute the hat; solo the kick; turn the kick down; pan the hat 30% left; color the pluck blue; delete the clap |
| Steps and notes | put the kick on every beat; put the clap on steps 5 and 13; clear the steps of the hat; write a house beat; quantize the pluck |
| Mixer | rename track 2 to Drums; add Reverb to track 2; remove Reverb from track 2; route the snare to track 4; reset track 3 |
| Playlist | name playlist track 1 to Intro; name the playlist tracks after the channels |
| Plugins | set cutoff on Pluck to 40% |
| Questions | what is in this project; which effects are there |

"Write a house beat" needs channels named after drums, such as Kick, Snare, Clap or Hat.

## Connecting your own AI

An AI app that can start local [MCP](https://modelcontextprotocol.io) servers can work on the open project too:

1. Press **Connect your AI...** in the Assistant's window. The connection stays open until Lemon Studio closes.
2. Add a server to the AI app: the command is the Lemon Studio program, the only argument is `--mcp`.

The AI can read the project, its notes, plugins and their controls, and propose
[commands](control-plane.md). It can't change anything itself: each proposal waits for you to apply or discard it. What
it reads goes to the maker of the AI app under that app's terms.

The address and a token that is new on each run are kept in `ai-connection.txt` in the user folder. On Linux and macOS
only your user can read the file.
