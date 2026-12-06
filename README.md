<div align="center">
<h2>Streaming music player built with rust and ratatui.</h2>
<img src="examples/music-player.png">
</div>

---  
**Dependencies** 
- yt-dlp
- mpv

**Features**
- Autoplay
- Repeat
- Shuffle
- Radio playlist
- Search
- History

**Installation**  
  
You need rust installed and configured then:  
``````
git clone https://github.com/GhaniIswa/music-player
cd music-player
cargo install --path .
``````
**Usage**  
  
Run it with music-player in terminal.  
Press f to search, press enter to play, other keybind is present at the bottom (keyboard driven).

**Config**  
  
You can change it's color with hex by creating "config" inside of it.  
`~/.config/music-player/`  
There is an examples in examples/config.
  
Tested on Arch Linux, should work on other Linux distros.
