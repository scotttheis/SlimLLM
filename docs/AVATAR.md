# The Assistant tab and its character

The **Assistant** tab is the same conversation as Chat with a 3D character beside it. The
character looks at you, moves while you talk, speaks with Voice and, if you let it, acts out
what it says. Everything below can also be done over MCP ([MCP.md](MCP.md)).

## Get a character

SlimLLM shows **VRM** files (`.vrm`, versions 1.0 and 0.x). The Windows
download comes with one, Kiana; she is copied to your avatars once, and a deleted one stays away. Make one (for
example in VRoid Studio) or download one whose license allows your use.

1. Open the Assistant tab.
2. Under PERSONALITY in the right bar, press **Folder**.
3. Put the `.vrm` file in that folder, then pick it in the **Avatar** list. The choice is remembered.

Under the list are the character's name, its authors and its license, as the file states them.
Check the license before you show the character to others.

A character with chest, seat, belly or twist bones moves those too; what a file can have is in
[AVATAR_MODELS.md](AVATAR_MODELS.md).

## Look around

| Do this | What happens |
|---|---|
| Drag with the left button | Turns the character |
| Drag with the right button | Moves it |
| Mouse wheel | Closer or further |
| Double-click | Front view, in the middle again |
| Mouse key, upper right corner | Its eyes follow the mouse (blue) or not |
| **Pause character** | It stands still and uses less power |

It only moves while this tab is showing and the window is not minimised.

## Personality and voice

**Personality** is remembered per character, and any personality can go on any character.
**Default** is the same conversation as Chat; its pane holds the assistant's **Name**. **New**
and **Edit** open a second pane with:

- **Name** and **Personality in words**, which the model is told in this tab only. With Default, writing in the
  box makes a personality with the character's name.
- **Voice**, with **Preview**. While an answer is read aloud the mouth follows the words.
- **Animations**: **Male**, **Female** or **Both**, a switch and **Try** for each gesture.
  A character set to Female also stands in a softer way.

## Light

The round key beside the message box, at the lower right, opens a full wheel of 14 lighting
choices; the choice is remembered. **None** is SlimLLM's own soft light and **Flat** shows only the paint. **Solid**,
**Material Preview** and **Rendered** follow Blender's views of those names, with the values
Blender starts with. The others are staged:

| Light | What it does |
|-|-|
| **Studio** | Three-point portrait light: a main lamp, a soft one, and one behind |
| **Rembrandt** | One warm lamp from high at the side; the far cheek is in shadow |
| **Rim Light** | Lamps behind it draw a bright edge around a dark figure |
| **Sunset** | A low golden sun and a cool sky |
| **Moonlight** | Pale blue light from above |
| **Neon** | Pink from one side, blue from the other |
| **Noir** | Black and white with hard shadows |
| **Toon** | Flat steps of shade and a dark edge |
| **Clay** | One clay all over, to see the shape without its colours |

Rendered, Studio, Rembrandt, Sunset, Moonlight and Noir cast shadows.

A click beside an open lighting wheel, Gestures panel or closet closes it. A drag, which turns
the character, leaves it open.

## Gestures and moods

**Gestures**, in the character's upper left corner, opens a panel: eight gestures, hand poses,
jokes, moves such as dancing and sitting, and 67 moods. Press one to see it; **Stop** ends it.
Where hands meet, or rest on the hips, they are fitted to the character and what it is wearing.

In a conversation it moves by itself in two ways:

- **Words in a reply** set off a gesture (for example "I don't know" shrugs).
- **The model says how it feels.** With **Natural Movements** on, the model is asked to put a
  hidden tag such as `[hungry]` in its reply. SlimLLM takes the tag out, so you never see or
  hear it, and the character acts it out. Small models may write few tags or none.

**Natural Movements** also lets you ask for things in words: "sit down", "dance", "make your
jacket red". The model can pose it, play motions, hide parts and change colors. The character
file is never changed. How well this works depends on the model;
[MCP.md](MCP.md) lists the tools it gets.

## Outfits

A character with other clothes has a hanger button before **Gestures**, in the upper left corner.
It opens the closet in the left pane, in place of the chat: a shirt on a hanger for each outfit,
with its name, **Everyday** (its usual clothes) first. One click on a shirt changes the clothes,
and the choice is remembered. You can also just talk: "let's go exercising" lets the model
change the clothes itself (how well depends on the model).

**Folder** in the closet opens the closet folder. Two small files there make an outfit;
[CLOSET.md](CLOSET.md) shows how to make them and what to do when one is skipped.

### Wings and tails

Some outfits have wings or a tail that really move, such as Kora's Demon and Angel outfits. They stir a
little by themselves. To move them yourself, press **Gestures**: **Wings** or **Tail** stands at
the top while such an outfit is on.

- **Flap** beats the wings three times.
- **Spread** and **Fold** stay, also while the character waves or nods. **Stop** ends them.
- **Swish** swings the tail.

With **Natural Movements** on you can also ask: "fold your wings". They hold still
when you ask it to stop swaying; its body then stands still too.

## Background

**History**, at the foot of the left pane, shows your saved chats in the left pane; open one, or press History again, to get the conversation back.

The **Personality** and **Background** headings in the right bar open and close their groups. They stay as you left them.

**Background** puts a picture behind the character:

- **None**, **Picture** or **Slideshow** (from folders you add, changing as often as you set).
- **By time of day**: morning (5-11), day (11-17), evening (17-21) and night (21-5), each with
  its own folder.
- **Drift slowly** moves a still picture gently.

PNG, JPG, WebP and GIF work; animated GIF and WebP move. Videos (MP4, WebM, MKV, MOV, M4V,
AVI) play too, looped and without sound; a slideshow folder may mix them with pictures. Video
needs [FFmpeg](https://ffmpeg.org) on your computer (or set `[audio] ffmpeg` in
`slimllm.toml`). It is decoded on the processor, so it takes no graphics memory from the model.

## Access

**Access** gives the model your files and commands **without asking**, as the CLI button does
(see [GUI.md](GUI.md)). It applies only to messages sent from this tab, and is off again after
a new chat or a restart. **Agents.md** sends your agents file with each message.

## If something looks wrong

| What you see | Try |
|---|---|
| "No avatars yet" | Put a `.vrm` file in the folder that **Folder** opens. |
| A message about the graphics card | The computer's OpenGL could not draw the character; update the graphics driver. |
| It does not move | Turn **Pause character** off. |
| No moods in replies | Turn **Natural Movements** on; try a larger model. |
| A face or movement is missing | The character file has no such face or bone. |
