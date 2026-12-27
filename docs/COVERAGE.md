# Coverage

What Sweep should find on a Mac, and whether it does. There are two lists:

1. Everything that **Mole V1.42.0** cleans or shows: [app caches](#app-caches), [developer](#developer), [user](#user), [system](#system), [browsers](#browsers), [purge](#purge), [installers](#installers) and [optimize](#optimize).
2. What a careful **audit** of a Mac looks at, by [category](#audit-requirements). The requirements are in [skill-categories.md](reference/skill-categories.md).

`sweep coverage` counts the rows, and `sweep coverage --gaps` lists what is missing.

**Credit:** the first list was made from the source of [Mole](https://github.com/tw93/mole/tree/V1.42.0) by tw93, Copyright (c) 2025 tw93, [MIT licence](../NOTICE). V1.42.0 is the last version we may use. Later ones are under the GPL: do not read them for this.

## How to read the tables

| Column | Meaning |
|---|---|
| Mole target | The path or command in Mole. `*` is one name and `**` any number of folders. `<...>` and the words in brackets stand for what Mole works out while it runs. A path ending in `/*` means what is in the folder, not the folder |
| Sweep | The rules or commands that find it, `partly` in front of them if something is missing, or `gap` |
| Tier | Of the rule: 1 safest, 2 check first, 3 personal, 4 keep. For a gap it is a proposal, and `-` means that it has none |
| Note | For a gap, what a rule has to look out for |

"Mapped" does not mean "cleaned". Sweep never cleans tiers 3 and 4, and a rule may be stricter than Mole, for example about age.

Some notes start with words that tell which gaps need more than a rule file:

| Words | Meaning |
|---|---|
| Blocked | The path guard refuses the place, and that does not change. A rule of tier 1 to 3 is refused. One of tier 4 is accepted, but a scan then lists the place under "Found but not offered", without a size. Everything else needs a way of its own, such as `sweep large` has for single files |
| Needs the engine | A rule cannot say this yet, for example "all versions but the newest" |
| Needs an administrator | The place belongs to root, and Sweep never asks for a password. A rule with `requires_admin: true` shows it and cannot clean it |
| Planned | Somebody works on it |
| Not a cleanup | Repairs or settings. They free no space and need a decision first |

## How to keep it up to date

- **With a new rule,** replace `gap` in its rows by the rule's id in backticks, set its tier, and write in the note only what is still worth knowing. A rule for something that is in neither list goes to [Only in Sweep](#only-in-sweep).
- **Do not add or remove rows of the first list.** They come from Mole. [`scripts/mole-targets.py`](../scripts/mole-targets.py) gets the list from its source, and `scripts/mole-targets.py --check` compares it with this file. That goes online, so CI does not do it.
- **`cargo test -p sweep-cli coverage` fails** if a rule or command does not exist, if a tier is not that of the rule, or if a rule is in no row.

Not in the first list: what is only a comment in Mole, such as the caches of CocoaPods and Flutter, its uninstaller, and the hints in `lib/clean/hints.sh`, which repeat other targets.

## App caches

From `app_caches.sh`, and the cloud, office and virtualization parts of `user.sh`. Except where the note says more, a rule needs the name of the app's process in `in_use`.

| Mole target | Sweep | Tier | Note |
|---|---|---|---|
| `~/Library/Application Support/discord/Cache/*` | gap | 1 | Discord cache |
| `~/Library/Application Support/legcord/Cache/*` | gap | 1 | Legcord cache |
| `~/Library/Application Support/Slack/Cache/*` | gap | 1 | Slack cache |
| `~/Library/Caches/us.zoom.xos/*` | `user.app_caches` | 1 | |
| `~/Library/Caches/com.tencent.xinWeChat/*` | gap | 1 | WeChat cache |
| `~/Library/Caches/ru.keepcoder.Telegram/*` | gap | 1 | Telegram cache |
| `~/Library/Caches/com.microsoft.teams2/*` | gap | 1 | Microsoft Teams cache |
| `~/Library/Caches/net.whatsapp.WhatsApp/*` | gap | 1 | WhatsApp cache |
| `~/Library/Caches/com.skype.skype/*` | gap | 1 | Skype cache |
| `~/Library/Caches/com.tencent.meeting/*` | gap | 1 | Tencent Meeting cache |
| `~/Library/Caches/com.tencent.WeWorkMac/*` | gap | 1 | WeCom cache |
| `~/Library/Caches/com.tencent.qq/*` | gap | 1 | QQ cache |
| `~/Library/Caches/com.feishu.*/*` | gap | 1 | Feishu cache |
| `~/Library/Application Support/Microsoft/Teams/Cache/*` | gap | 1 | Microsoft Teams legacy cache |
| `~/Library/Application Support/Microsoft/Teams/Application Cache/*` | gap | 1 | Microsoft Teams legacy application cache |
| `~/Library/Application Support/Microsoft/Teams/Code Cache/*` | gap | 1 | Microsoft Teams legacy code cache |
| `~/Library/Application Support/Microsoft/Teams/GPUCache/*` | gap | 1 | Microsoft Teams legacy GPU cache |
| `~/Library/Application Support/Microsoft/Teams/logs/*` | gap | 1 | Microsoft Teams legacy logs |
| `~/Library/Application Support/Microsoft/Teams/tmp/*` | gap | 1 | Microsoft Teams legacy temp files |
| `~/Library/Caches/dd.work.exclusive4aliding/*` | gap | 1 | DingTalk iDingTalk cache |
| `~/Library/Caches/com.alibaba.AliLang.osx/*` | gap | 1 | AliLang security component |
| `~/Library/Application Support/iDingTalk/log/*` | gap | 1 | DingTalk logs |
| `~/Library/Application Support/iDingTalk/holmeslogs/*` | gap | 1 | DingTalk holmes logs |
| `~/Library/Caches/com.openai.chat/*` | gap | 1 | ChatGPT cache |
| `~/Library/Caches/com.anthropic.claudefordesktop/*` | gap | 1 | Claude desktop cache |
| `~/Library/Logs/Claude/*` | partly `user.old_logs` | 1 | Only `.log` files and crash reports that are 30 days old |
| `~/Library/Caches/com.lmstudio.lmstudio/*` | gap | 1 | LM Studio cache |
| `~/Library/Caches/com.bohemiancoding.sketch3/*` | gap | 1 | Sketch cache |
| `~/Library/Application Support/com.bohemiancoding.sketch3/cache/*` | gap | 1 | Sketch app cache |
| `~/Library/Caches/Adobe/*` | gap | 1 | Adobe cache |
| `~/Library/Caches/com.adobe.*/*` | gap | 1 | Adobe app caches |
| `~/Library/Caches/com.figma.Desktop/*` | gap | 1 | Figma cache |
| `~/Library/Application Support/Adobe/Common/Media Cache Files/*` | gap | 1 | Adobe media cache. Not while an Adobe app runs |
| `~/Movies/**/*.fcpbundle/**/Render Files/High Quality Media` | gap | 4 | Blocked: `~/Movies`. Final Cut Pro generated media |
| `~/Movies/**/*.fcpbundle/**/Transcoded Media/Proxy Media` | gap | 4 | Blocked: `~/Movies`. Final Cut Pro generated media |
| `~/Library/Caches/net.telestream.screenflow10/*` | gap | 1 | ScreenFlow cache |
| `~/Library/Caches/com.apple.FinalCut/*` | gap | 1 | Final Cut Pro cache |
| `~/Library/Caches/com.blackmagic-design.DaVinciResolve/*` | gap | 1 | DaVinci Resolve cache |
| `~/Movies/CacheClip/*` | gap | 4 | Blocked: `~/Movies`. DaVinci Resolve CacheClip |
| `~/Library/Caches/com.adobe.PremierePro.*/*` | gap | 1 | Premiere Pro cache |
| `~/Library/Caches/org.blenderfoundation.blender/*` | gap | 1 | Blender cache |
| `~/Library/Caches/com.maxon.cinema4d/*` | gap | 1 | Cinema 4D cache |
| `~/Library/Caches/com.autodesk.*/*` | gap | 1 | Autodesk cache |
| `~/Library/Caches/com.sketchup.*/*` | gap | 1 | SketchUp cache |
| `~/Library/Caches/com.tw93.MiaoYan/*` | gap | 1 | MiaoYan cache |
| `~/Library/Caches/com.klee.desktop/*` | gap | 1 | Klee cache |
| `~/Library/Caches/klee_desktop/*` | gap | 1 | Klee desktop cache |
| `~/Library/Caches/com.orabrowser.app/*` | gap | 1 | Ora browser cache |
| `~/Library/Caches/com.filo.client/*` | gap | 1 | Filo cache |
| `~/Library/Caches/com.flomoapp.mac/*` | gap | 1 | Flomo cache |
| `~/Library/Application Support/Quark/Cache/videoCache/*` | gap | 1 | Quark video cache |
| `~/Library/Containers/com.ranchero.NetNewsWire-Evergreen/Data/Library/Caches/*` | gap | 1 | NetNewsWire cache |
| `~/Library/Containers/com.ideasoncanvas.mindnode/Data/Library/Caches/*` | gap | 1 | MindNode cache |
| `~/.cache/kaku/*` | gap | 1 | Kaku cache |
| `~/Library/Application Support/spacedrive/thumbnails/*` | gap | 1 | Spacedrive thumbnails |
| `~/Library/Containers/is.follow/Data/Library/Application Support/Folo/Cache/Cache_Data/*` | gap | 1 | Folo cache |
| `~/Library/Caches/com.spotify.client/*` | gap | 1 | Spotify streaming cache. Never `PersistentCache`, which has the offline music. Mole skips both if there is any |
| `~/Library/Caches/com.apple.Music` | gap | 1 | Apple Music cache |
| `~/Library/Caches/com.apple.podcasts` | gap | 1 | Podcasts cache. Never downloaded episodes, those are in a group container |
| `~/Library/Containers/com.apple.podcasts/Data/tmp/StreamedMedia` | gap | 1 | Podcasts that were streamed. Never downloaded episodes |
| `~/Library/Containers/com.apple.podcasts/Data/tmp/*.heic` | gap | 2 | Podcasts artwork cache |
| `~/Library/Containers/com.apple.podcasts/Data/tmp/*.img` | gap | 2 | Podcasts image cache |
| `~/Library/Containers/com.apple.podcasts/Data/tmp/*CFNetworkDownload*.tmp` | gap | 2 | Podcasts download temp |
| `~/Library/Caches/com.apple.TV/*` | gap | 1 | Apple TV cache |
| `~/Library/Caches/tv.plex.player.desktop` | gap | 1 | Plex cache |
| `~/Library/Caches/com.netease.163music` | gap | 1 | NetEase Music cache |
| `~/Library/Caches/com.tencent.QQMusic/*` | gap | 1 | QQ Music cache |
| `~/Library/Caches/com.tencent.QQMusicMac/*` | gap | 1 | QQ Music Mac cache |
| `~/Library/Containers/com.tencent.QQMusicMac/Data/Library/Application Support/QQMusicMac/iRRCache/*` | gap | 1 | QQ Music streaming cache |
| `~/Library/Containers/com.tencent.QQMusicMac/Data/Library/Application Support/QQMusicMac/iLog/*` | gap | 1 | QQ Music logs |
| `~/Library/Containers/com.tencent.QQMusicMac/Data/Library/Application Support/QQMusicMac/iCache/*` | gap | 2 | QQ Music cache. Check that no downloads are in it |
| `~/Library/Containers/com.tencent.QQMusicMac/Data/Library/Application Support/QQMusicMac/iTemp/*` | gap | 2 | QQ Music temp files |
| `~/Library/Containers/com.tencent.QQMusicMac/Data/Library/Caches/*` | gap | 1 | QQ Music container cache |
| `~/Library/Caches/com.kugou.mac/*` | gap | 1 | Kugou Music cache |
| `~/Library/Caches/com.kuwo.mac/*` | gap | 1 | Kuwo Music cache |
| `~/Library/Caches/com.colliderli.iina` | gap | 1 | IINA cache |
| `~/Library/Caches/org.videolan.vlc` | gap | 1 | VLC cache |
| `~/Library/Caches/io.mpv` | gap | 1 | MPV cache |
| `~/Library/Caches/com.iqiyi.player` | gap | 1 | iQIYI cache |
| `~/Library/Caches/com.tencent.tenvideo` | gap | 1 | Tencent Video cache |
| `~/Library/Containers/com.tencent.tenvideo/Data/Library/Application Support/Upgrade/*` | gap | 1 | Tencent Video old installer |
| `~/Library/Containers/com.tencent.tenvideo/Data/Library/Application Support/VideoNative/*` | gap | 1 | Tencent Video native cache |
| `~/Library/Containers/com.tencent.tenvideo/Data/Library/Application Support/documentCache/*` | gap | 1 | Tencent Video document cache |
| `~/Library/Caches/tv.danmaku.bili/*` | gap | 1 | Bilibili cache |
| `~/Library/Caches/com.douyu.*/*` | gap | 1 | Douyu cache |
| `~/Library/Caches/com.huya.*/*` | gap | 1 | Huya cache |
| `~/Library/Containers/com.wuziqi.SenPlayer/Data/tmp/videoCache/*` | gap | 2 | SenPlayer video cache |
| `~/Library/Caches/smart.stremio*/*` | gap | 1 | Stremio cache |
| `~/Library/Application Support/stremio/stremio-server/stremio-cache/*` | gap | 1 | Stremio server cache |
| `~/Library/Caches/net.xmac.aria2gui` | gap | 1 | Aria2 cache |
| `~/Library/Caches/org.m0k.transmission` | gap | 1 | Transmission cache |
| `~/Library/Caches/com.qbittorrent.qBittorrent` | gap | 1 | qBittorrent cache |
| `~/Library/Caches/com.downie.Downie-*` | gap | 1 | Downie cache |
| `~/Library/Caches/com.folx.*/*` | gap | 1 | Folx cache |
| `~/Library/Caches/com.charlessoft.pacifist/*` | gap | 1 | Pacifist cache |
| `~/Library/Application Support/com.NeatDownloadManager/<number>` | gap | 2 | Needs the engine: only numbered folders with an old `seg.x0`. Never `NeatDB.db` |
| `~/Library/Caches/com.valvesoftware.steam/*` | gap | 1 | Steam cache |
| `~/Library/Application Support/Steam/htmlcache/*` | gap | 1 | Steam web cache |
| `~/Library/Application Support/Steam/appcache/*` | gap | 1 | Steam app cache |
| `~/Library/Application Support/Steam/depotcache/*` | gap | 1 | Steam depot cache |
| `~/Library/Application Support/Steam/steamapps/shadercache/*` | gap | 1 | Steam shader cache |
| `~/Library/Application Support/Steam/logs/*` | gap | 1 | Steam logs |
| `~/Library/Caches/com.epicgames.EpicGamesLauncher/*` | gap | 1 | Epic Games cache |
| `~/Library/Caches/com.blizzard.Battle.net/*` | gap | 1 | Battle.net cache |
| `~/Library/Application Support/Battle.net/Cache/*` | gap | 1 | Battle.net app cache |
| `~/Library/Caches/com.ea.*/*` | gap | 1 | EA Origin cache |
| `~/Library/Caches/com.gog.galaxy/*` | gap | 1 | GOG Galaxy cache |
| `~/Library/Caches/com.riotgames.*/*` | gap | 1 | Riot Games cache |
| `~/Library/Application Support/minecraft/logs/*` | gap | 1 | Minecraft logs |
| `~/Library/Application Support/minecraft/crash-reports/*` | gap | 1 | Minecraft crash reports, by age |
| `~/Library/Application Support/minecraft/webcache/*` | gap | 1 | Minecraft web cache |
| `~/Library/Application Support/minecraft/webcache2/*` | gap | 1 | Minecraft web cache 2 |
| `~/.lunarclient/game-cache/*` | gap | 1 | Lunar Client game cache |
| `~/.lunarclient/launcher-cache/*` | gap | 1 | Lunar Client launcher cache |
| `~/.lunarclient/logs/*` | gap | 1 | Lunar Client logs |
| `~/.lunarclient/offline/*/logs/*` | gap | 1 | Lunar Client offline logs |
| `~/.lunarclient/offline/files/*/logs/*` | gap | 1 | Lunar Client offline file logs |
| `~/Library/Caches/net.pcsx2.PCSX2/*` | gap | 1 | PCSX2 cache |
| `~/Library/Application Support/PCSX2/cache/*` | gap | 1 | PCSX2 shader cache |
| `~/Library/Logs/PCSX2/*` | partly `user.old_logs` | 1 | Only `.log` files and crash reports that are 30 days old |
| `~/Library/Caches/net.rpcs3.rpcs3/*` | gap | 1 | RPCS3 cache |
| `~/Library/Application Support/rpcs3/logs/*` | gap | 1 | RPCS3 logs |
| `~/Library/Caches/com.youdao.YoudaoDict` | gap | 1 | Youdao Dictionary cache |
| `~/Library/Caches/com.eudic.*` | gap | 1 | Eudict cache |
| `~/Library/Caches/com.bob-build.Bob` | gap | 1 | Bob Translation cache |
| `~/Library/Caches/com.cleanshot.*` | gap | 1 | CleanShot cache |
| `~/Library/Caches/com.reincubate.camo` | gap | 1 | Camo cache |
| `~/Library/Caches/com.xnipapp.xnip` | gap | 1 | Xnip cache |
| `~/Library/Caches/com.readdle.smartemail-Mac` | gap | 1 | Spark cache |
| `~/Library/Caches/com.airmail.*` | gap | 1 | Airmail cache |
| `~/Library/Caches/com.todoist.mac.Todoist` | gap | 1 | Todoist cache |
| `~/Library/Caches/com.any.do.*` | gap | 1 | Any.do cache |
| `~/.zcompdump*` | gap | 1 | zsh completions, built again. A few kB |
| `~/.lesshst` | gap | 3 | What the user searched for in `less`. A trace: for `sweep privacy` |
| `~/.viminfo.tmp` | gap | 2 | Left when Vim crashed, a few kB |
| `~/.wget-hsts` | gap | 3 | Which sites need encryption, and with it which were visited |
| `~/.cacher/logs/*` | gap | 1 | Cacher logs |
| `~/.kite/logs/*` | gap | 1 | Kite logs |
| `~/Library/Caches/dev.warp.Warp-Stable/*` | gap | 1 | Warp cache |
| `~/Library/Logs/warp.log` | partly `user.old_logs` | 1 | Only `.log` files and crash reports that are 30 days old |
| `~/Library/Caches/SentryCrash/Warp/*` | gap | 1 | Warp Sentry crash reports |
| `~/Library/Caches/com.mitchellh.ghostty/*` | gap | 1 | Ghostty cache |
| `~/Library/Caches/com.runjuu.Input-Source-Pro/*` | gap | 1 | Input Source Pro cache |
| `~/Library/Caches/macos-wakatime.WakaTime/*` | gap | 1 | WakaTime cache |
| `~/Library/Application Support/WeType/com.onevcat.Kingfisher.ImageCache.WeType/*` | gap | 1 | WeType image cache |
| `~/Library/Application Support/WeType/DictUpdate/*` | gap | 1 | WeType dictionary updates |
| `~/Library/Application Support/mihomo-party/Cache/*` | gap | 1 | mihomo-party cache |
| `~/Library/Application Support/mihomo-party/Code Cache/*` | gap | 1 | mihomo-party code cache |
| `~/Library/Application Support/mihomo-party/GPUCache/*` | gap | 1 | mihomo-party GPU cache |
| `~/Library/Application Support/mihomo-party/DawnGraphiteCache/*` | gap | 1 | mihomo-party Dawn cache |
| `~/Library/Application Support/mihomo-party/DawnWebGPUCache/*` | gap | 1 | mihomo-party WebGPU cache |
| `~/Library/Application Support/mihomo-party/logs/*` | gap | 1 | mihomo-party logs |
| `~/Library/Caches/ws.stash.app.mac/*` | gap | 1 | Stash cache |
| `~/Library/Caches/notion.id/*` | `user.app_caches` | 1 | |
| `~/Library/Caches/md.obsidian/*` | gap | 1 | Obsidian cache |
| `~/Library/Caches/com.logseq.*/*` | gap | 1 | Logseq cache |
| `~/Library/Caches/com.bear-writer.*/*` | gap | 1 | Bear cache |
| `~/Library/Caches/com.evernote.*/*` | gap | 1 | Evernote cache |
| `~/Library/Caches/com.yinxiang.*/*` | gap | 1 | Yinxiang Note cache |
| `~/Library/Caches/com.runningwithcrayons.Alfred/*` | gap | 1 | Alfred cache |
| `~/Library/Caches/cx.c3.theunarchiver/*` | gap | 1 | The Unarchiver cache |
| `~/Library/Caches/com.teamviewer.*/*` | gap | 1 | TeamViewer cache |
| `~/Library/Caches/com.anydesk.*/*` | gap | 1 | AnyDesk cache |
| `~/Library/Caches/com.todesk.*/*` | gap | 1 | ToDesk cache |
| `~/Library/Caches/com.sunlogin.*/*` | gap | 1 | Sunlogin cache |
| `~/Library/Caches/com.dropbox.*` | gap | 2 | Dropbox cache. May hold files that are not uploaded yet. Not while the app runs |
| `~/Library/Caches/com.getdropbox.dropbox` | gap | 2 | Dropbox cache. May hold files that are not uploaded yet. Not while the app runs |
| `~/Library/Caches/com.google.GoogleDrive` | gap | 2 | Google Drive cache. May hold files that are not uploaded yet. Not while the app runs |
| `~/Library/Caches/com.baidu.netdisk` | gap | 2 | Baidu Netdisk cache. May hold files that are not uploaded yet. Not while the app runs |
| `~/Library/Caches/com.alibaba.teambitiondisk` | gap | 2 | Alibaba Cloud cache. May hold files that are not uploaded yet. Not while the app runs |
| `~/Library/Caches/com.box.desktop` | gap | 2 | Box cache. May hold files that are not uploaded yet. Not while the app runs |
| `~/Library/Caches/com.microsoft.OneDrive` | gap | 2 | OneDrive cache. May hold files that are not uploaded yet. Not while the app runs |
| `~/Library/Caches/com.microsoft.Word` | gap | 1 | Microsoft Word cache |
| `~/Library/Containers/com.microsoft.Word/Data/Library/Caches/*` | gap | 1 | Microsoft Word container cache |
| `~/Library/Containers/com.microsoft.Word/Data/tmp/*` | gap | 2 | Microsoft Word temp files |
| `~/Library/Containers/com.microsoft.Word/Data/Library/Logs/*` | gap | 1 | Microsoft Word container logs |
| `~/Library/Caches/com.microsoft.Excel` | gap | 1 | Microsoft Excel cache |
| `~/Library/Containers/com.microsoft.Excel/Data/Library/Caches/*` | gap | 1 | Microsoft Excel container cache |
| `~/Library/Containers/com.microsoft.Excel/Data/tmp/*` | gap | 2 | Microsoft Excel temp files |
| `~/Library/Containers/com.microsoft.Excel/Data/Library/Logs/*` | gap | 1 | Microsoft Excel container logs |
| `~/Library/Caches/com.microsoft.Powerpoint` | gap | 1 | Microsoft PowerPoint cache |
| `~/Library/Caches/com.microsoft.Outlook/*` | gap | 2 | Outlook cache. Not while Outlook runs |
| `~/Library/Caches/com.apple.iWork.*` | gap | 1 | Apple iWork cache |
| `~/Library/Caches/com.kingsoft.wpsoffice.mac` | gap | 1 | WPS Office cache |
| `~/Library/Caches/org.mozilla.thunderbird/*` | gap | 1 | Thunderbird cache |
| `~/Library/Caches/com.apple.mail/*` | gap | 2 | Apple Mail cache. Not while Mail runs |
| `~/Library/Caches/com.utmapp.UTM/*` | gap | 1 | UTM app cache |
| `~/Library/Containers/com.utmapp.UTM/Data/Library/Caches/*` | gap | 1 | UTM sandbox cache |
| `~/Library/Containers/com.utmapp.UTM/Data/tmp/*` | gap | 2 | UTM temporary files |
| `~/Library/Caches/com.vmware.fusion` | gap | 1 | VMware Fusion cache |
| `~/Library/Caches/com.parallels.*` | gap | 1 | Parallels cache |
| `~/VirtualBox VMs/.cache` | gap | 2 | Next to virtual machines. Never the folder above it |
| `~/Library/Caches/lima/download/by-url-sha256/*` | gap | 1 | Lima download cache |
| `~/.vagrant.d/tmp/*` | gap | 1 | Vagrant temporary files |

## Developer

From `dev.sh`, `brew.sh`, `maven.sh`, and the Xcode and editor parts of `app_caches.sh`. Where a tool has a cleanup command, one of the two rows is enough: the command, or the folder to the Trash.

| Mole target | Sweep | Tier | Note |
|---|---|---|---|
| `~/Library/Developer/Xcode/DerivedData/*` | `xcode.derived_data` | 1 | |
| `~/Library/Developer/CoreSimulator/Caches/*` | `simulator.caches` | 1 | |
| `~/Library/Developer/CoreSimulator/Devices/*/data/tmp/*` | gap | 2 | Temporary files of simulators. `simulator.app_caches` has only those of apps. Not while one is booted |
| `~/Library/Logs/CoreSimulator/*` | partly `user.old_logs` | 1 | Only `.log` files and crash reports that are 30 days old |
| `~/Library/Caches/com.apple.dt.Xcode/*` | gap | 1 | Xcode cache. Not while Xcode runs |
| `~/Library/Developer/Xcode/iOS Device Logs/*` | gap | 2 | Crash reports of test devices. May be the only copy, so by age |
| `~/Library/Developer/Xcode/watchOS Device Logs/*` | gap | 2 | Crash reports of test devices. May be the only copy, so by age |
| `~/Library/Developer/Xcode/Products/*` | gap | 2 | Build products. Look for `.xcarchive` and `.dSYM` first, those are tier 3 |
| `~/Library/Developer/Xcode/DocumentationCache/*` | gap | 1 | Xcode documentation. Not while Xcode runs |
| `~/Library/Developer/Xcode/DocumentationIndex/*` | gap | 1 | Xcode documentation. Not while Xcode runs |
| `xcrun simctl delete unavailable` | `xcode.unavailable_simulators` | 2 | The same command |
| `~/.vscode/extensions/<named in .obsolete>` | gap | 2 | Needs the engine: the folder names are in the file `.obsolete` |
| `~/.vscode-insiders/extensions/<named in .obsolete>` | gap | 2 | Needs the engine: the folder names are in the file `.obsolete` |
| `~/.cursor/extensions/<named in .obsolete>` | gap | 2 | Needs the engine: the folder names are in the file `.obsolete` |
| `~/Library/Application Support/Code/logs/*` | gap | 1 | VS Code logs |
| `~/Library/Application Support/Code/Cache/*` | gap | 1 | VS Code cache |
| `~/Library/Application Support/Code/CachedExtensions/*` | gap | 1 | VS Code extension cache |
| `~/Library/Application Support/Code/CachedData/*` | gap | 1 | VS Code data cache |
| `~/Library/Application Support/Code/WebStorage/*/CacheStorage/*` | gap | 2 | Offline data of web views, not only a cache |
| `~/Library/Caches/com.sublimetext.*/*` | gap | 1 | Sublime Text cache |
| `~/Library/Caches/Zed/*` | gap | 1 | Zed cache |
| `~/Library/Logs/Zed/*` | partly `user.old_logs` | 1 | Only `.log` files and crash reports that are 30 days old |
| `~/Library/Application Support/CodeBuddyExtension/Cache/*` | gap | 1 | CodeBuddy Extension cache |
| `~/Library/Application Support/CodeBuddyExtension/logs/*` | gap | 1 | CodeBuddy Extension logs |
| `~/Library/Application Support/CodeBuddy CN/Cache/*` | gap | 1 | CodeBuddy CN cache |
| `~/Library/Application Support/CodeBuddy CN/CachedData/*` | gap | 1 | CodeBuddy CN cached data |
| `~/Library/Application Support/CodeBuddy CN/CachedExtensionVSIXs/*` | gap | 1 | CodeBuddy CN extension cache |
| `~/Library/Application Support/CodeBuddy CN/Code Cache/*` | gap | 1 | CodeBuddy CN code cache |
| `~/Library/Application Support/CodeBuddy CN/GPUCache/*` | gap | 1 | CodeBuddy CN GPU cache |
| `~/Library/Application Support/CodeBuddy CN/DawnGraphiteCache/*` | gap | 1 | CodeBuddy CN Dawn cache |
| `~/Library/Application Support/CodeBuddy CN/DawnWebGPUCache/*` | gap | 1 | CodeBuddy CN WebGPU cache |
| `~/Library/Application Support/CodeBuddy CN/logs/*` | gap | 1 | CodeBuddy CN logs |
| `corepack cache clean` | gap | 1 | Downloaded versions of yarn and pnpm. New command in `tool.rs`, or the next row |
| `~/.cache/node/corepack/*` | gap | 1 | Downloaded versions of yarn and pnpm. `$COREPACK_HOME` can move it |
| `uv cache prune` | gap | 1 | Removes only what nothing uses. New command in `tool.rs`, `uv cache dir` says where. Preferred to the next row |
| `~/.cache/uv/*` | gap | 2 | uv cache. Environments can link into it, so prefer `uv cache prune` |
| `conda clean --yes --index-cache --tarballs --logfiles` | gap | 1 | New command in `tool.rs`, has `--dry-run`. Not `--packages`: environments link to those |
| `~/.conda/pkgs` | gap | 2 | conda packages. Mole only shows them. Environments link to them, so review only |
| `~/anaconda3/pkgs` | gap | 2 | conda packages. Mole only shows them. Environments link to them, so review only |
| `~/miniconda3/pkgs` | gap | 2 | conda packages. Mole only shows them. Environments link to them, so review only |
| `~/miniforge3/pkgs` | gap | 2 | conda packages. Mole only shows them. Environments link to them, so review only |
| `~/mambaforge/pkgs` | gap | 2 | conda packages. Mole only shows them. Environments link to them, so review only |
| `npm cache clean --force` | `npm.cache` | 1 | The same command |
| `pnpm store prune` | `pnpm.store` | 2 | The same command |
| `~/.bun/install/cache/*` | gap | 1 | bun cache. `bun pm cache` says where |
| `~/.tnpm/_cacache/*` | gap | 1 | tnpm cache |
| `~/.tnpm/_logs/*` | gap | 1 | tnpm logs |
| `~/.yarn/cache/*` | gap | 1 | Yarn 2 and later. Its usual place is `~/.yarn/berry/cache`, so cover both |
| `~/Library/Caches/Yarn/*` | `yarn.cache` | 1 | To the Trash |
| `bun pm cache rm` | gap | 1 | New command in `tool.rs`, or the row above to the Trash. One of them is enough |
| `~/.npm/_cacache/*` | `npm.cache` | 1 | `npm cache clean` empties it |
| `~/.npm/_npx/*` | gap | 2 | Packages that `npx` runs from here. Not while node runs |
| `~/.npm/_logs/*` | gap | 1 | npm logs |
| `~/.npm/_prebuilds/*` | gap | 1 | Downloaded binaries of npm packages |
| `pip3 cache purge` | `pip.cache` | 1 | The same command |
| `~/.pyenv/cache/*` | gap | 1 | pyenv cache |
| `~/.cache/poetry/*` | gap | 1 | Poetry on Linux. On a Mac it is `~/Library/Caches/pypoetry`. Never its folder `virtualenvs` |
| `~/.cache/ruff/*` | gap | 1 | Ruff cache |
| `~/.cache/mypy/*` | gap | 1 | MyPy cache |
| `~/.pytest_cache/*` | gap | 1 | Pytest cache |
| `~/.jupyter/runtime/*` | gap | 2 | Connection files of kernels. Not while Jupyter runs. On a Mac they are in `~/Library/Jupyter/runtime` |
| `~/.cache/huggingface/*` | partly `huggingface.hub` | 3 | Missing: `datasets`, `xet`, `assets`. Keep `token` and `stored_tokens`. Mole skips the folder by default |
| `~/.cache/torch/*` | gap | 3 | Has downloaded models in `hub`, and Sweep treats models as tier 3 |
| `~/.cache/tensorflow/*` | gap | 2 | TensorFlow downloads |
| `~/.cache/wandb/*` | gap | 2 | Weights & Biases downloads |
| `go clean -modcache` | gap | 2 | New command in `tool.rs`. The files in `~/go/pkg/mod` are read-only, so the Trash is no option. Private modules may be gone from the server |
| `go clean -cache` | `go.build_cache` | 1 | The same command |
| `mise cache clear` | gap | 1 | New command in `tool.rs`, or the next row to the Trash |
| `~/Library/Caches/mise/*` | gap | 1 | mise cache. `$MISE_CACHE_DIR` can move it |
| `~/.cargo/registry/cache/*` | `cargo.registry` | 1 | |
| `~/.cargo/git/*` | `cargo.registry` | 1 | |
| `~/.rustup/downloads/*` | gap | 1 | Rust downloads cache |
| `~/.rbenv/cache/*` | gap | 1 | rbenv download cache |
| `~/.gem/specs/*` | gap | 1 | List of Ruby gems |
| `~/.gem/ruby/*/cache/*.gem` | gap | 1 | gem package cache |
| `~/.bundle/cache/*` | gap | 1 | Ruby Bundler cache |
| `~/.cpan/build/*` | gap | 1 | CPAN build artifacts |
| `~/.cpan/sources/*` | gap | 1 | CPAN source cache |
| `~/.rustup/toolchains/*` | gap | 2 | Mole only counts them. Sizes, and `rustup toolchain uninstall` for single ones |
| `~/.docker/buildx/cache/*` | gap | 1 | Docker BuildX cache |
| `docker system prune --filter until=720h` | partly `docker.build_cache` | 2 | Mole only names the command. Missing: a list of images, containers and volumes. Never run `system prune`, it removes stopped containers |
| `~/Library/Group Containers/*dev.orbstack/data` | gap | 4 | Mole only shows it. Holds images, containers and volumes, like `docker.vm_disk` |
| `nix-collect-garbage --delete-older-than 30d` | gap | 2 | New command in `tool.rs`, has `--dry-run`. Older generations cannot be restored afterwards |
| `~/.kube/cache/*` | gap | 4 | Blocked: `~/.kube` |
| `~/.local/share/containers/storage/tmp/*` | gap | 2 | Podman temporary files. Not while Podman runs |
| `~/.aws/cli/cache/*` | gap | 4 | Blocked: `~/.aws`. AWS CLI cache |
| `~/.config/gcloud/logs/*` | gap | 4 | Blocked: `~/.config/gcloud`. Google Cloud logs |
| `~/.azure/logs/*` | gap | 1 | Azure CLI logs |
| `~/.cache/typescript/*` | gap | 1 | TypeScript cache |
| `~/.cache/electron/*` | gap | 1 | Electron cache |
| `~/.cache/node-gyp/*` | gap | 1 | node-gyp cache |
| `~/.node-gyp/*` | gap | 1 | Node headers for native modules. Newer versions use `~/Library/Caches/node-gyp`, so cover both |
| `~/.turbo/cache/*` | gap | 1 | Turbo cache |
| `~/.vite/cache/*` | gap | 1 | Vite cache |
| `~/.cache/vite/*` | gap | 1 | Vite global cache |
| `~/.cache/webpack/*` | gap | 1 | Webpack cache |
| `~/.parcel-cache/*` | gap | 1 | Parcel cache |
| `~/.cache/eslint/*` | gap | 1 | ESLint cache |
| `~/.cache/prettier/*` | gap | 1 | Prettier cache |
| `~/Library/Android/sdk/ndk/*` | gap | 2 | Mole only counts them. Projects ask for exact versions, so review only |
| `/Library/Developer/Xcode/DocumentationCache/DeveloperDocumentation*.index` | gap | 2 | Needs an administrator: a rule can only show it. Only old indexes, keep the newest |
| `~/Library/Developer/XCTestDevices` | gap | 2 | Copies of simulators for parallel tests. Not while Xcode or a test runs |
| `/Library/Developer/CoreSimulator/Caches/*` | gap | 2 | Needs an administrator: a rule can only show it. Often several GB |
| `~/Library/Developer/Xcode/iOS DeviceSupport/*/Symbols/System/Library/Caches/*` | gap | 2 | Not a cache: most of the symbols of that version are here. Part of the row with the versions, so no rule of its own |
| `~/Library/Developer/Xcode/iOS DeviceSupport/*.log` | gap | 1 | Logs of copying device support |
| `~/Library/Developer/Xcode/watchOS DeviceSupport/*/Symbols/System/Library/Caches/*` | gap | 2 | Not a cache: most of the symbols of that version are here. Part of the row with the versions, so no rule of its own |
| `~/Library/Developer/Xcode/watchOS DeviceSupport/*.log` | gap | 1 | Logs of copying device support |
| `~/Library/Developer/Xcode/tvOS DeviceSupport/*/Symbols/System/Library/Caches/*` | gap | 2 | Not a cache: most of the symbols of that version are here. Part of the row with the versions, so no rule of its own |
| `~/Library/Developer/Xcode/tvOS DeviceSupport/*.log` | gap | 1 | Logs of copying device support |
| `/Library/Developer/CoreSimulator/Volumes/*` | gap | 2 | Simulator runtimes, 5 to 8 GB each. Never delete the files: `simctl runtime delete` with a new command in `tool.rs`, and only for one that nothing uses |
| `/Library/Developer/CoreSimulator/Cryptex/*` | gap | 2 | Simulator runtimes, 5 to 8 GB each. Never delete the files: `simctl runtime delete` with a new command in `tool.rs`, and only for one that nothing uses |
| `~/Library/Developer/CoreSimulator/Profiles/Runtimes/*/Contents/Resources/RuntimeRoot/System/Library/Caches/*` | gap | 2 | Inside a simulator runtime of an old Xcode. Rare |
| `~/Library/Caches/Google/AndroidStudio*/*` | gap | 1 | Android Studio cache |
| `~/.android/build-cache/*` | gap | 1 | Android build cache |
| `~/.android/cache/*` | gap | 1 | Android SDK cache |
| `~/Library/Developer/Xcode/UserData/IB Support/*` | gap | 1 | Interface Builder cache. Not while Xcode runs. `UserData/Previews` next to it is worth a rule too |
| `~/.cache/swift-package-manager/*` | gap | 1 | Swift packages. Not while Xcode or `swift` runs |
| `~/Library/Caches/org.swift.swiftpm/*` | gap | 1 | Swift packages. Not while Xcode or `swift` runs |
| `~/.expo/expo-go/*` | gap | 1 | Expo Go cache |
| `~/.expo/android-apk-cache/*` | gap | 1 | Expo Android APK cache |
| `~/.expo/ios-simulator-app-cache/*` | gap | 1 | Expo iOS simulator app cache |
| `~/.expo/native-modules-cache/*` | gap | 1 | Expo native modules cache |
| `~/.expo/schema-cache/*` | gap | 1 | Expo schema cache |
| `~/.expo/template-cache/*` | gap | 1 | Expo template cache |
| `~/.expo/versions-cache/*` | gap | 1 | Expo versions cache |
| `~/Library/Developer/Xcode/iOS DeviceSupport/*` | gap | 2 | Needs the engine: keep the newest versions. Mole keeps 2. 1 to 3 GB each, copied again from the device |
| `~/Library/Developer/Xcode/watchOS DeviceSupport/*` | gap | 2 | Needs the engine: keep the newest versions. Mole keeps 2. 1 to 3 GB each, copied again from the device |
| `~/Library/Developer/Xcode/tvOS DeviceSupport/*` | gap | 2 | Needs the engine: keep the newest versions. Mole keeps 2. 1 to 3 GB each, copied again from the device |
| `~/.sbt/boot/*` | gap | 1 | SBT boot cache |
| `~/.sbt/launchers/*` | gap | 1 | SBT launcher cache |
| `~/.ivy2/cache/*` | gap | 1 | Ivy cache |
| `~/.gradle/caches/build-cache-*/*` | `gradle.caches` | 2 | Sweep offers all of `~/.gradle/caches` |
| `~/.gradle/notifications/*` | gap | 1 | Notes about shown messages, a few bytes |
| `~/.gradle/daemon/*` | partly `gradle.daemon_logs` | 1 | Missing: the registry of running daemons next to the logs. A few kB, so the logs may be enough |
| `~/.gradle/workers/*` | gap | 1 | Temporary files of Gradle workers. Not while a daemon runs |
| `~/Library/Application Support/JetBrains/Toolbox/apps/*/ch-*/<version>` | gap | 2 | Needs the engine: keep the current version and the newest other one. The old one is the way back |
| `~/Library/Logs/JetBrains/*` | `jetbrains.logs`, `user.old_logs` | 1 | Logs of each IDE version. Others, such as Toolbox, after 30 days |
| `~/Library/Application Support/Claude/claude-code/<version>` | gap | 2 | Needs the engine: keep the version in use and the newest other one. The old one is the way back |
| `~/Library/Application Support/Claude/claude-code-vm/<version>` | gap | 2 | Needs the engine: keep the version in use and the newest other one. The old one is the way back |
| `~/.local/share/claude/versions/<version>` | gap | 2 | Needs the engine: keep the version in use and the newest other one. The old one is the way back |
| `~/.local/share/cursor-agent/versions/<version>` | gap | 2 | Needs the engine: keep the version in use and the newest other one. The old one is the way back |
| `~/.copilot/pkg/universal/<version>` | gap | 2 | Needs the engine: keep the version in use and the newest other one. The old one is the way back |
| `~/.composer/cache/*` | gap | 1 | PHP Composer cache (legacy) |
| `~/Library/Caches/composer/*` | gap | 1 | PHP Composer cache |
| `~/.nuget/packages/*` | gap | 2 | NuGet packages. Projects build from here, so they need a restore afterwards |
| `~/.cache/bazel/*` | gap | 2 | Bazel on Linux. On a Mac it is `/private/var/tmp/_bazel_<user>`. Read-only files |
| `~/.cache/zig/*` | gap | 1 | Zig cache |
| `~/Library/Caches/deno/*` | gap | 1 | Deno cache |
| `~/.cache/terraform/*` | gap | 1 | Terraform cache |
| `~/.grafana/cache/*` | gap | 1 | Grafana cache |
| `~/.prometheus/data/wal/*` | gap | 4 | Not a cache: the newest measurements, before Prometheus writes them to its database. Skip |
| `~/.jenkins/workspace/*/target/*` | gap | 2 | Build output. Not while Jenkins runs |
| `~/.cache/gitlab-runner/*` | gap | 1 | GitLab Runner cache |
| `~/.github/cache/*` | gap | 1 | GitHub Actions cache |
| `~/.circleci/cache/*` | gap | 1 | CircleCI cache |
| `~/.sonar/*` | gap | 1 | Only `~/.sonar/cache`. Settings can be next to it |
| `~/Library/Caches/com.sequel-ace.sequel-ace/*` | gap | 1 | Sequel Ace cache |
| `~/Library/Caches/com.eggerapps.Sequel-Pro/*` | gap | 1 | Sequel Pro cache |
| `~/Library/Caches/redis-desktop-manager/*` | gap | 1 | Redis Desktop Manager cache |
| `~/Library/Caches/com.navicat.*` | gap | 1 | Navicat cache |
| `~/Library/Caches/com.dbeaver.*` | gap | 1 | DBeaver cache |
| `~/Library/Caches/com.redis.RedisInsight` | gap | 1 | Redis Insight cache |
| `~/Library/Caches/com.postmanlabs.mac/*` | `user.app_caches` | 1 | |
| `~/Library/Caches/com.konghq.insomnia/*` | gap | 1 | Insomnia cache |
| `~/Library/Caches/com.tinyapp.TablePlus/*` | gap | 1 | TablePlus cache |
| `~/Library/Caches/com.getpaw.Paw/*` | gap | 1 | Paw API cache |
| `~/Library/Caches/com.charlesproxy.charles/*` | gap | 1 | Charles Proxy cache |
| `~/Library/Caches/com.proxyman.NSProxy/*` | gap | 1 | Proxyman cache |
| `~/.cache/codex-runtimes/*` | gap | 2 | Needs the engine: only incomplete ones. Complete ones have the Node and Python that Codex uses |
| `~/.codex` | gap | 3 | Mole only shows it. Split it: sessions and history tier 3, `auth.json` tier 4, logs tier 1. Never a live SQLite file |
| `~/.gemini/antigravity-browser-profile/Default/Cache/*` | gap | 1 | Antigravity browser cache. The rest of the folder is a browser profile, so name it in `never_touch` |
| `~/.gemini/antigravity-browser-profile/Default/Code Cache/*` | gap | 1 | Antigravity code cache. The rest of the folder is a browser profile, so name it in `never_touch` |
| `~/.gemini/antigravity-browser-profile/Default/GPUCache/*` | gap | 1 | Antigravity GPU cache. The rest of the folder is a browser profile, so name it in `never_touch` |
| `~/.gemini/antigravity-browser-profile/Default/DawnGraphiteCache/*` | gap | 1 | Antigravity Dawn cache. The rest of the folder is a browser profile, so name it in `never_touch` |
| `~/.gemini/antigravity-browser-profile/Default/DawnWebGPUCache/*` | gap | 1 | Antigravity WebGPU cache. The rest of the folder is a browser profile, so name it in `never_touch` |
| `~/.gemini/antigravity-browser-profile/GraphiteDawnCache/*` | gap | 1 | Antigravity Graphite cache. The rest of the folder is a browser profile, so name it in `never_touch` |
| `~/.gemini/antigravity-browser-profile/component_crx_cache/*` | gap | 1 | Antigravity component cache. Downloaded installers of extensions, not the extensions. The rest of the folder is a browser profile, so name it in `never_touch` |
| `~/.gemini/antigravity-browser-profile/extensions_crx_cache/*` | gap | 1 | Antigravity extension cache. Downloaded installers of extensions, not the extensions. The rest of the folder is a browser profile, so name it in `never_touch` |
| `~/.gemini/tmp/*` | gap | 3 | Not only temporary files: Gemini CLI keeps chats and restore points here |
| `~/.gemini/antigravity-browser-profile/Default/Service Worker/CacheStorage/*` | gap | 3 | Antigravity offline caches of websites. Some websites keep work in it. The rest of the folder is a browser profile, so name it in `never_touch` |
| `~/.cache/chrome-devtools-mcp/chrome-profile/Default/Cache/*` | gap | 1 | Chrome DevTools MCP browser cache. The rest of the folder is a browser profile, so name it in `never_touch` |
| `~/.cache/chrome-devtools-mcp/chrome-profile/Default/Code Cache/*` | gap | 1 | Chrome DevTools MCP code cache. The rest of the folder is a browser profile, so name it in `never_touch` |
| `~/.cache/chrome-devtools-mcp/chrome-profile/Default/GPUCache/*` | gap | 1 | Chrome DevTools MCP GPU cache. The rest of the folder is a browser profile, so name it in `never_touch` |
| `~/.cache/chrome-devtools-mcp/chrome-profile/Default/DawnGraphiteCache/*` | gap | 1 | Chrome DevTools MCP Dawn cache. The rest of the folder is a browser profile, so name it in `never_touch` |
| `~/.cache/chrome-devtools-mcp/chrome-profile/Default/DawnWebGPUCache/*` | gap | 1 | Chrome DevTools MCP WebGPU cache. The rest of the folder is a browser profile, so name it in `never_touch` |
| `~/.cache/chrome-devtools-mcp/chrome-profile/Default/DawnCache/*` | gap | 1 | Chrome DevTools MCP Dawn cache. The rest of the folder is a browser profile, so name it in `never_touch` |
| `~/.cache/chrome-devtools-mcp/chrome-profile/Default/GrShaderCache/*` | gap | 1 | Chrome DevTools MCP shader cache. The rest of the folder is a browser profile, so name it in `never_touch` |
| `~/.cache/chrome-devtools-mcp/chrome-profile/Default/GraphiteDawnCache/*` | gap | 1 | Chrome DevTools MCP Graphite cache. The rest of the folder is a browser profile, so name it in `never_touch` |
| `~/.cache/chrome-devtools-mcp/chrome-profile/GraphiteDawnCache/*` | gap | 1 | Chrome DevTools MCP Graphite cache. The rest of the folder is a browser profile, so name it in `never_touch` |
| `~/.cache/chrome-devtools-mcp/chrome-profile/component_crx_cache/*` | gap | 1 | Chrome DevTools MCP component cache. Downloaded installers of extensions, not the extensions. The rest of the folder is a browser profile, so name it in `never_touch` |
| `~/.cache/chrome-devtools-mcp/chrome-profile/extensions_crx_cache/*` | gap | 1 | Chrome DevTools MCP extension cache. Downloaded installers of extensions, not the extensions. The rest of the folder is a browser profile, so name it in `never_touch` |
| `~/.cache/chrome-devtools-mcp/chrome-profile/Default/Service Worker/CacheStorage/*` | gap | 3 | Chrome DevTools MCP offline caches of websites. Some websites keep work in it. The rest of the folder is a browser profile, so name it in `never_touch` |
| `<project>/.claude/worktrees/*` | gap | 3 | Mole only shows them unless told otherwise. May hold work that is nowhere else. Needs the engine: `git status` and unpushed commits |
| `~/Library/Caches/com.unity3d.*/*` | gap | 1 | Unity cache |
| `~/Library/Caches/com.mongodb.compass/*` | gap | 1 | MongoDB Compass cache |
| `~/Library/Caches/com.github.GitHubDesktop/*` | gap | 1 | GitHub Desktop cache |
| `~/Library/Caches/SentryCrash/*` | gap | 1 | Crash reports that apps did not send yet |
| `~/Library/Caches/KSCrash/*` | gap | 1 | KSCrash reports |
| `~/Library/Caches/com.crashlytics.data/*` | gap | 1 | Crashlytics data |
| `~/Library/Application Support/Antigravity/Cache/*` | gap | 1 | Antigravity cache |
| `~/Library/Application Support/Antigravity/Code Cache/*` | gap | 1 | Antigravity code cache |
| `~/Library/Application Support/Antigravity/GPUCache/*` | gap | 1 | Antigravity GPU cache |
| `~/Library/Application Support/Antigravity/DawnGraphiteCache/*` | gap | 1 | Antigravity Dawn cache |
| `~/Library/Application Support/Antigravity/DawnWebGPUCache/*` | gap | 1 | Antigravity WebGPU cache |
| `~/Library/Application Support/Filo/production/Cache/*` | gap | 1 | Filo cache |
| `~/Library/Application Support/Filo/production/Code Cache/*` | gap | 1 | Filo code cache |
| `~/Library/Application Support/Filo/production/GPUCache/*` | gap | 1 | Filo GPU cache |
| `~/Library/Application Support/Filo/production/DawnGraphiteCache/*` | gap | 1 | Filo Dawn cache |
| `~/Library/Application Support/Filo/production/DawnWebGPUCache/*` | gap | 1 | Filo WebGPU cache |
| `~/Library/Application Support/Claude/Cache/*` | gap | 1 | Claude cache |
| `~/Library/Application Support/Claude/Code Cache/*` | gap | 1 | Claude code cache |
| `~/Library/Application Support/Claude/GPUCache/*` | gap | 1 | Claude GPU cache |
| `~/Library/Application Support/Claude/DawnGraphiteCache/*` | gap | 1 | Claude Dawn cache |
| `~/Library/Application Support/Claude/DawnWebGPUCache/*` | gap | 1 | Claude WebGPU cache |
| `~/Library/Application Support/Claude/sentry/*` | gap | 1 | Claude sentry cache |
| `~/Library/Application Support/Claude/pending-uploads/*` | gap | 3 | Files of the user that are not sent yet |
| `~/Library/Application Support/Qoder/Cache/*` | gap | 1 | Qoder cache |
| `~/Library/Application Support/Qoder/CachedData/*` | gap | 1 | Qoder cached data |
| `~/Library/Application Support/Qoder/CachedExtensionVSIXs/*` | gap | 1 | Qoder extension cache |
| `~/Library/Application Support/Qoder/Code Cache/*` | gap | 1 | Qoder code cache |
| `~/Library/Application Support/Qoder/GPUCache/*` | gap | 1 | Qoder GPU cache |
| `~/Library/Application Support/Qoder/DawnGraphiteCache/*` | gap | 1 | Qoder Dawn cache |
| `~/Library/Application Support/Qoder/DawnWebGPUCache/*` | gap | 1 | Qoder WebGPU cache |
| `~/Library/Application Support/Qoder/logs/*` | gap | 1 | Qoder logs |
| `~/.cache/prisma/*` | gap | 1 | Prisma cache |
| `~/.cache/opencode/*` | gap | 1 | OpenCode cache |
| `~/.local/share/opencode/snapshot/*` | gap | 3 | What OpenCode needs to undo its changes |
| `~/.local/share/opencode/log/*` | gap | 1 | OpenCode logs |
| `~/Library/Caches/ms-playwright/*` | `system.protected_caches` | 4 | Test tools run these browsers. Mole skips them by default |
| `~/Library/Application Support/com.wondershare.Installer/*` | gap | 2 | Rest of an installer |
| `~/.local/share/cursor-agent/**/*.log` | gap | 1 | Cursor Agent logs, after 7 days |
| `~/.gitconfig.lock` | gap | 4 | Empty. Git is running, or crashed and says so. Not worth a rule |
| `~/.gitconfig.bak*` | gap | 3 | Copies of the user's settings, a few kB |
| `~/.oh-my-zsh/cache/*` | gap | 1 | Oh My Zsh cache |
| `~/.config/fish/fish_history.bak*` | gap | 3 | Shell history. Belongs next to the `privacy.*_history` rules |
| `~/.bash_history.bak*` | gap | 3 | Shell history. Belongs next to the `privacy.*_history` rules |
| `~/.zsh_history.bak*` | gap | 3 | Shell history. Belongs next to the `privacy.*_history` rules |
| `~/.cache/pre-commit/*` | gap | 1 | pre-commit tools. `pre-commit gc` would remove only unused ones |
| `~/.cache/curl/*` | gap | 1 | curl cache |
| `~/.cache/wget/*` | gap | 1 | wget cache |
| `~/Library/Caches/curl/*` | gap | 1 | macOS curl cache |
| `~/Library/Caches/wget/*` | gap | 1 | macOS wget cache |
| `~/.hex/cache/*` | gap | 1 | Hex cache |
| `~/.cabal/packages/*` | gap | 1 | Cabal install cache |
| `~/.opam/download-cache/*` | gap | 1 | Opam cache |
| `~/Library/Caches/Homebrew/*` | `homebrew.cache` | 1 | `brew cleanup` empties it |
| `/opt/homebrew/var/homebrew/locks/*` | gap | 4 | Empty files. Removing one while `brew` runs breaks it. Not worth a rule |
| `/usr/local/var/homebrew/locks/*` | gap | 4 | Empty files. Removing one while `brew` runs breaks it. Not worth a rule |
| `brew cleanup --prune=30` | `homebrew.cache` | 1 | Sweep uses `--prune=all` |
| `brew autoremove` | gap | 2 | Left out on purpose: it uninstalls programs. Could be shown with `--dry-run` |
| `~/.m2/repository/*` | gap | 2 | Mole skips it by default. `mvn install` puts your own packages here, and those may be the only copy |

## User

From `user.sh` and `apps.sh`.

| Mole target | Sweep | Tier | Note |
|---|---|---|---|
| `~/.Trash/*` | gap | 2 | Moving it to the Trash frees nothing. Show the size and let the user empty it in Finder |
| `~/Library/Caches/*` | partly `user.app_caches` | 1 | A rule for all apps is refused on purpose. Missing: every app that has no rule. The rows with single apps are the list to work through |
| `~/Library/Logs/*` | partly `user.old_logs` | 1 | Only `.log` files and crash reports that are 30 days old |
| `~/Library/Preferences/com.apple.recentitems.plist` | gap | 3 | Recent items. A trace, not space: for `sweep privacy`. Newer macOS versions use `.sfl3` and `.sfl4` |
| `~/Library/Application Support/com.apple.sharedfilelist/com.apple.LSSharedFileList.RecentApplications.sfl2` | gap | 3 | Recent items. A trace, not space: for `sweep privacy`. Newer macOS versions use `.sfl3` and `.sfl4` |
| `~/Library/Application Support/com.apple.sharedfilelist/com.apple.LSSharedFileList.RecentDocuments.sfl2` | gap | 3 | Recent items. A trace, not space: for `sweep privacy`. Newer macOS versions use `.sfl3` and `.sfl4` |
| `~/Library/Application Support/com.apple.sharedfilelist/com.apple.LSSharedFileList.RecentServers.sfl2` | gap | 3 | Recent items. A trace, not space: for `sweep privacy`. Newer macOS versions use `.sfl3` and `.sfl4` |
| `~/Library/Application Support/com.apple.sharedfilelist/com.apple.LSSharedFileList.RecentHosts.sfl2` | gap | 3 | Recent items. A trace, not space: for `sweep privacy`. Newer macOS versions use `.sfl3` and `.sfl4` |
| `~/Library/Application Support/com.apple.sharedfilelist/com.apple.LSSharedFileList.RecentApplications.sfl` | gap | 3 | Recent items. A trace, not space: for `sweep privacy`. Newer macOS versions use `.sfl3` and `.sfl4` |
| `~/Library/Application Support/com.apple.sharedfilelist/com.apple.LSSharedFileList.RecentDocuments.sfl` | gap | 3 | Recent items. A trace, not space: for `sweep privacy`. Newer macOS versions use `.sfl3` and `.sfl4` |
| `~/Library/Application Support/com.apple.sharedfilelist/com.apple.LSSharedFileList.RecentServers.sfl` | gap | 3 | Recent items. A trace, not space: for `sweep privacy`. Newer macOS versions use `.sfl3` and `.sfl4` |
| `~/Library/Application Support/com.apple.sharedfilelist/com.apple.LSSharedFileList.RecentHosts.sfl` | gap | 3 | Recent items. A trace, not space: for `sweep privacy`. Newer macOS versions use `.sfl3` and `.sfl4` |
| `~/Downloads/*.download` | gap | 2 | Unfinished download. Only if nothing has it open and it is some days old |
| `~/Downloads/*.crdownload` | gap | 2 | Unfinished download. Only if nothing has it open and it is some days old |
| `~/Downloads/*.part` | gap | 2 | Unfinished download. Only if nothing has it open and it is some days old |
| `~/Library/Mail Downloads/*` | gap | 2 | The same on older macOS versions, after 30 days. Not while Mail runs |
| `~/Library/Containers/com.apple.mail/Data/Library/Mail Downloads/*` | gap | 4 | Blocked: `~/Library/Containers/com.apple.mail`. Copies of attachments that were opened. Mole takes them after 30 days |
| `$DARWIN_USER_TEMP_DIR/**` | gap | 2 | Blocked: `/var/folders`. macOS cleans it itself after 3 days |
| `$DARWIN_USER_CACHE_DIR/**` | gap | 4 | Blocked: `/var/folders`. macOS manages it itself |
| `~/**/.DS_Store` | gap | 3 | How the user arranged folders in Finder, a few kB each. No space to gain |
| `~/Library/Messages/StickerCache/*` | gap | 4 | Blocked: `~/Library/Messages`. Messages sticker cache |
| `~/Library/Messages/Caches/Previews/Attachments/*` | gap | 4 | Blocked: `~/Library/Messages`. Messages preview attachment cache |
| `~/Library/Messages/Caches/Previews/StickerCache/*` | gap | 4 | Blocked: `~/Library/Messages`. Messages preview sticker cache |
| `~/Library/Application Support/CrashReporter/**` | gap | 1 | Notes about crashes, after 30 days |
| `~/Library/Application Support/com.apple.idleassetsd/**` | gap | 2 | Videos of the screen saver, after 30 days. Downloaded again |
| `~/Library/Saved Application State/*` | gap | 2 | Windows that apps open again after a restart. By app, never as a whole |
| `~/Library/Caches/com.apple.photoanalysisd` | gap | 2 | Photo analysis cache. macOS keeps it itself. Measure it on a Mac before writing a rule |
| `~/Library/Caches/com.apple.akd` | gap | 2 | Apple ID cache. macOS keeps it itself. Measure it on a Mac before writing a rule |
| `~/Library/Caches/com.apple.WebKit.Networking/*` | gap | 2 | WebKit network cache. macOS keeps it itself. Measure it on a Mac before writing a rule |
| `~/Library/DiagnosticReports/*` | gap | 1 | Crash reports. macOS uses `~/Library/Logs/DiagnosticReports`, which `user.old_logs` has |
| `~/Library/Caches/com.apple.QuickLook.thumbnailcache` | gap | 1 | Quick Look on older macOS versions. Now in `/private/var/folders`, see `qlmanage -r cache` |
| `~/Library/Caches/Quick Look/*` | gap | 1 | Quick Look on older macOS versions. Now in `/private/var/folders`, see `qlmanage -r cache` |
| `~/Library/Caches/com.apple.iconservices*` | gap | 1 | Icon cache. Built again at once |
| `~/Library/IdentityCaches/*` | gap | 2 | Identity caches. macOS keeps it itself. Measure it on a Mac before writing a rule |
| `~/Library/Suggestions/*` | gap | 4 | Blocked: `~/Library/Suggestions`. Siri suggestions cache |
| `~/Library/Calendars/Calendar Cache` | gap | 4 | Blocked: `~/Library/Calendars`. Calendar cache |
| `~/Library/Application Support/AddressBook/Sources/*/Photos.cache` | gap | 4 | Blocked: `~/Library/Application Support/AddressBook`. Address Book photo cache |
| `~/Library/Containers/com.apple.wallpaper.agent/Data/Library/Caches/*` | gap | 2 | Wallpaper agent cache. macOS keeps it itself. Measure it on a Mac before writing a rule |
| `~/Library/Containers/com.apple.mediaanalysisd/Data/Library/Caches/*` | gap | 2 | What macOS worked out about photos. Said to grow to many GB on some Macs, so measure it first |
| `~/Library/Containers/com.apple.mediaanalysisd/Data/tmp/*` | gap | 2 | What macOS worked out about photos. Said to grow to many GB on some Macs, so measure it first |
| `~/Library/Containers/com.apple.AppStore/Data/Library/Caches/*` | gap | 2 | App Store cache. macOS keeps it itself. Measure it on a Mac before writing a rule |
| `~/Library/Containers/com.apple.configurator.xpc.InternetService/Data/tmp/*` | gap | 2 | Apple Configurator temp files. macOS keeps it itself. Measure it on a Mac before writing a rule |
| `~/Library/Containers/com.apple.wallpaper.extension.aerials/Data/tmp/*` | gap | 2 | Wallpaper aerials temp files. macOS keeps it itself. Measure it on a Mac before writing a rule |
| `~/Library/Containers/com.apple.geod/Data/tmp/*` | gap | 2 | Geod temp files. macOS keeps it itself. Measure it on a Mac before writing a rule |
| `~/Library/Containers/com.apple.stocks/Data/Library/Caches/*` | gap | 2 | Stocks cache. macOS keeps it itself. Measure it on a Mac before writing a rule |
| `~/Library/Application Support/com.apple.wallpaper/aerials/thumbnails/*` | gap | 1 | Wallpaper aerials thumbnails |
| `~/Library/Caches/com.apple.helpd/*` | gap | 2 | macOS Help system cache. macOS keeps it itself. Measure it on a Mac before writing a rule |
| `~/Library/Caches/GeoServices/*` | gap | 2 | Maps geo tile cache. macOS keeps it itself. Measure it on a Mac before writing a rule |
| `~/Library/Containers/com.apple.AvatarUI.AvatarPickerMemojiPicker/Data/Library/Caches/*` | gap | 2 | Memoji picker cache. macOS keeps it itself. Measure it on a Mac before writing a rule |
| `~/Library/Containers/com.apple.AMPArtworkAgent/Data/Library/Caches/*` | gap | 2 | Music album art cache. macOS keeps it itself. Measure it on a Mac before writing a rule |
| `~/Library/Containers/com.apple.CoreDevice.CoreDeviceService/Data/Library/Caches/*` | gap | 2 | CoreDevice service cache. macOS keeps it itself. Measure it on a Mac before writing a rule |
| `~/Library/Containers/com.apple.NeptuneOneExtension/Data/Library/Caches/*` | gap | 2 | Apple Intelligence extension cache. macOS keeps it itself. Measure it on a Mac before writing a rule |
| `~/Library/Containers/com.apple.AppleMediaServicesUI.UtilityExtension/Data/tmp/*` | gap | 2 | Apple Media Services temp files. macOS keeps it itself. Measure it on a Mac before writing a rule |
| `~/Library/Caches/com.apple.AppleMediaServices/*` | gap | 2 | Apple Media Services cache. macOS keeps it itself. Measure it on a Mac before writing a rule |
| `~/Library/Caches/com.apple.duetexpertd/*` | gap | 2 | Duet Expert cache. macOS keeps it itself. Measure it on a Mac before writing a rule |
| `~/Library/Caches/com.apple.parsecd/*` | gap | 2 | Parsecd cache. macOS keeps it itself. Measure it on a Mac before writing a rule |
| `~/Library/Caches/com.apple.python/*` | gap | 2 | Apple Python cache. macOS keeps it itself. Measure it on a Mac before writing a rule |
| `~/Library/Caches/com.apple.e5rt.e5bundlecache/*` | gap | 2 | Apple Intelligence runtime cache. macOS keeps it itself. Measure it on a Mac before writing a rule |
| `~/Library/Containers/*/Data/Library/Caches/*` | gap | 1 | A rule for all apps is refused on purpose. One rule per app, or a list of apps. Needs Full Disk Access |
| `~/Library/Group Containers/*/Logs/*` | gap | 1 | A rule for all apps is refused on purpose. One rule per app, or a list of apps. Never Apple's. Needs Full Disk Access |
| `~/Library/Group Containers/*/Library/Logs/*` | gap | 1 | A rule for all apps is refused on purpose. One rule per app, or a list of apps. Never Apple's. Needs Full Disk Access |
| `~/Library/Group Containers/*/tmp/*` | gap | 2 | A rule for all apps is refused on purpose. One rule per app, or a list of apps. Never Apple's. Needs Full Disk Access |
| `~/Library/Group Containers/*/Library/tmp/*` | gap | 2 | A rule for all apps is refused on purpose. One rule per app, or a list of apps. Never Apple's. Needs Full Disk Access |
| `~/Library/Group Containers/*/Caches/*` | gap | 1 | A rule for all apps is refused on purpose. One rule per app, or a list of apps. Never Apple's. Needs Full Disk Access |
| `~/Library/Group Containers/*/Library/Caches/*` | gap | 1 | A rule for all apps is refused on purpose. One rule per app, or a list of apps. Never Apple's. Needs Full Disk Access |
| `/Volumes/<disk>/.TemporaryItems` | gap | 4 | Blocked: hidden folders at the top of a disk |
| `/Volumes/<disk>/.Trashes` | gap | 4 | Blocked: hidden folders at the top of a disk. Finder empties it |
| `/Volumes/<disk>/**/.DS_Store` | gap | 3 | `._` files hold tags and other attributes on disks that are not APFS. Almost no space to gain |
| `/Volumes/<disk>/**/._*` | gap | 3 | `._` files hold tags and other attributes on disks that are not APFS. Almost no space to gain |
| `~/Library/Application Support/*/Code Cache/*` | gap | 1 | Apps built on Chromium. A rule for all apps is refused on purpose. One rule per app, or a list of apps. |
| `~/Library/Application Support/*/GPUCache/*` | gap | 1 | Apps built on Chromium. A rule for all apps is refused on purpose. One rule per app, or a list of apps. |
| `~/Library/Application Support/*/DawnCache/*` | gap | 1 | Apps built on Chromium. A rule for all apps is refused on purpose. One rule per app, or a list of apps. |
| `~/Library/Application Support/*/GrShaderCache/*` | gap | 1 | Apps built on Chromium. A rule for all apps is refused on purpose. One rule per app, or a list of apps. |
| `~/Library/Application Support/*/GraphiteDawnCache/*` | gap | 1 | Apps built on Chromium. A rule for all apps is refused on purpose. One rule per app, or a list of apps. |
| `~/Library/Application Support/*/DawnGraphiteCache/*` | gap | 1 | Apps built on Chromium. A rule for all apps is refused on purpose. One rule per app, or a list of apps. |
| `~/Library/Application Support/*/DawnWebGPUCache/*` | gap | 1 | Apps built on Chromium. A rule for all apps is refused on purpose. One rule per app, or a list of apps. |
| `~/Library/Application Support/*/Crashpad/completed/*` | gap | 1 | Apps built on Chromium. A rule for all apps is refused on purpose. One rule per app, or a list of apps. |
| `~/Library/Application Support/*/Cache/*` | gap | 1 | Apps built on Chromium. A rule for all apps is refused on purpose. One rule per app, or a list of apps. Never where the folder has no other sign of Chromium |
| `~/Library/Application Support/*/CachedData/*` | gap | 1 | Apps built on Chromium. A rule for all apps is refused on purpose. One rule per app, or a list of apps. Never where the folder has no other sign of Chromium |
| `~/Library/Group Containers/group.com.apple.contentdelivery/Logs/*` | gap | 1 | Logs of Apple's upload tools |
| `~/Library/Group Containers/group.com.apple.contentdelivery/Library/Logs/*` | gap | 1 | Logs of Apple's upload tools |
| `~/Library/iTunes/iPhone Software Updates/*.ipsw` | gap | 2 | Downloaded firmware, 5 to 10 GB each. Not during an update of a device |
| `~/Library/iTunes/iPad Software Updates/*.ipsw` | gap | 2 | Downloaded firmware, 5 to 10 GB each. Not during an update of a device |
| `~/Library/iTunes/iPod Software Updates/*.ipsw` | gap | 2 | Downloaded firmware, 5 to 10 GB each. Not during an update of a device |
| `~/Library/Group Containers/*.group.com.apple.configurator/**/*.ipsw` | gap | 2 | Downloaded firmware, 5 to 10 GB each. Not during an update of a device |
| `~/Library/Application Support/MobileSync/Backup` | gap | 3 | Mole only shows it. Often the largest personal item. Review only, the user deletes backups in Finder |
| `~/Library/Mail` | gap | 4 | Blocked: `~/Library/Mail`. Mole only shows it |
| `~/Library/Updates` | gap | 4 | Mole only shows it. An update may be waiting in it |
| `~/Library/Developer/Xcode/Archives` | `xcode.archives` | 3 | Mole only shows it |
| `~/.lmstudio/models` | `lm_studio.models` | 3 | Mole only shows it. `sweep models` removes single ones |
| `~/OrbStack` | gap | 4 | Mole only shows it. OrbStack mounts its containers and volumes here, so do not measure it twice |
| `~/.lima` | gap | 4 | Mole only shows it. The disks of virtual machines, also Colima's |
| `~/Library/pnpm/store` | `pnpm.store` | 2 | Mole only shows it |
| `docker system df` | partly `docker.build_cache` | 2 | Mole only shows it. Missing: images, containers and volumes. Volumes can hold databases, so tier 3 |
| `~/Library/Caches/{com,org,net,io}.* (app is gone)` | `sweep uninstall` | 2 | With `--orphans`, and in more folders than Mole |
| `~/Library/Logs/{com,org,net,io}.* (app is gone)` | `sweep uninstall` | 2 | With `--orphans`, and in more folders than Mole |
| `~/Library/Saved Application State/*.savedState (app is gone)` | `sweep uninstall` | 2 | With `--orphans`, and in more folders than Mole |
| `~/Library/Application Support/Claude/**/*.bundle (app is gone)` | gap | 2 | Several GB. `sweep uninstall` has it if the user removes the app with Sweep. Afterwards `--orphans` misses it, because the folder has no bundle id |
| `~/Library/Containers/*com.macpaw.CleanMyMac*` | gap | 2 | Empty container, no space to gain. macOS may refuse to remove it |

## System

From `system.sh`, and what the other files do in `/Library`. Mole asks for an administrator password for nearly all of it.

| Mole target | Sweep | Tier | Note |
|---|---|---|---|
| `/Library/Application Support/com.apple.idleassetsd/Customer/**` | gap | 2 | Needs an administrator: a rule can only show it. Often several GB. Better: turn the videos off in System Settings |
| `/Library/Apple/usr/share/rosetta/rosetta_update_bundle` | gap | 4 | Blocked: `/Library/Apple` |
| `~/Library/Caches/com.apple.rosetta.update` | gap | 2 | Rosetta 2 update |
| `~/Library/Caches/com.apple.amp.mediasevicesd` | gap | 2 | Media services. The name is misspelled in Mole, so it matches nothing |
| `/Library/Caches/**/*.cache` | gap | 2 | Needs an administrator: a rule can only show it. After 7 days. Never all of `/Library/Caches` |
| `/Library/Caches/**/*.tmp` | gap | 2 | Needs an administrator: a rule can only show it. After 7 days. Never all of `/Library/Caches` |
| `/Library/Caches/**/*.log` | gap | 2 | Needs an administrator: a rule can only show it. After 7 days. Never all of `/Library/Caches` |
| `/private/tmp/*` | gap | 2 | Files at the top level after 7 days. Those of the user need no administrator. Programs may still need them |
| `/private/var/tmp/*` | gap | 2 | Files at the top level after 7 days. Those of the user need no administrator. Programs may still need them |
| `/Library/Logs/DiagnosticReports/*` | gap | 2 | Needs an administrator: a rule can only show it. After 7 days |
| `/private/var/log/**/*.log` | gap | 2 | Needs an administrator: a rule can only show it. macOS rotates most of them itself |
| `/private/var/log/**/*.gz` | gap | 2 | Needs an administrator: a rule can only show it. macOS rotates most of them itself |
| `/private/var/log/**/*.asl` | gap | 2 | Needs an administrator: a rule can only show it. macOS rotates most of them itself |
| `/Library/Logs/Adobe/**` | gap | 2 | Needs an administrator: a rule can only show it. After 7 days |
| `/Library/Logs/CreativeCloud/**` | gap | 2 | Needs an administrator: a rule can only show it. After 7 days |
| `/Library/Logs/adobegc.log` | gap | 2 | Needs an administrator: a rule can only show it. After 7 days |
| `/Library/Updates/*` | gap | 4 | Blocked: `/Library/Updates`. An update may be waiting in it |
| `/macOS Install Data` | gap | 2 | Needs an administrator: a rule can only show it. Rest of an upgrade, after 14 days. Never while an update is waiting |
| `/Applications/Install macOS*.app` | gap | 2 | 12 to 17 GB. Only if it is older than the installed macOS or 14 days old. Belongs to root, so usually only shown |
| `/private/var/folders/*/*/X/*.code_sign_clone` | gap | 4 | Blocked: `/var/folders`. Copies of browsers, clones that take almost no space. Gone after a restart |
| `/Library/Caches/com.apple.iconservices.store` | gap | 2 | Needs an administrator: a rule can only show it. Built again at once |
| `/private/var/folders/*/*/C/*/com.apple.gpuarchiver` | gap | 4 | Blocked: `/var/folders`. Compiled graphics programs, which apps build again |
| `/private/var/folders/*/*/C/*/com.apple.metal` | gap | 4 | Blocked: `/var/folders`. Compiled graphics programs, which apps build again |
| `/private/var/folders/*/*/C/*/com.apple.metalfe` | gap | 4 | Blocked: `/var/folders`. Compiled graphics programs, which apps build again |
| `/private/var/db/diagnostics/**` | gap | 4 | Blocked: `/var/db`. The unified log, which macOS limits itself |
| `/private/var/db/DiagnosticPipeline/**` | gap | 4 | Blocked: `/var/db`. The unified log, which macOS limits itself |
| `/private/var/db/powerlog/**` | gap | 4 | Blocked: `/var/db`. Battery statistics |
| `/private/var/db/reportmemoryexception/MemoryLimitViolations/**` | gap | 4 | Blocked: `/var/db` |
| `tmutil delete /Volumes/*/Backups.backupdb/**/*.inProgress` | gap | 3 | A backup that did not finish, after 48 hours. Show it. Only `tmutil` may remove it, and it needs an administrator |
| `tmutil listlocalsnapshots /` | gap | 3 | Mole only counts them. A read-only list. Tell Time Machine's from those of macOS updates, and never suggest to delete the latter |
| `/Library/LaunchDaemons/*.plist (app is gone)` | partly `sweep audit` | 2 | Shown with the reason. Missing: removing it needs an administrator |
| `/Library/LaunchAgents/*.plist (app is gone)` | partly `sweep audit` | 2 | Shown with the reason. Missing: removing it needs an administrator |
| `/Library/PrivilegedHelperTools/* (app is gone)` | gap | 2 | Needs an administrator: a rule can only show it. `sweep audit` does not look here yet |

## Browsers

From `user.sh`. The folders in `Application Support` are browser profiles, with passwords, cookies and history next to the caches.

| Mole target | Sweep | Tier | Note |
|---|---|---|---|
| `/Applications/Google Chrome.app/Contents/Frameworks/*/Versions/*` | gap | 2 | Needs the engine: keep the current version. The app usually belongs to the user who installed it. Changing a signed app needs care |
| `~/Applications/Google Chrome.app/Contents/Frameworks/*/Versions/*` | gap | 2 | Needs the engine: keep the current version. The app usually belongs to the user who installed it. Changing a signed app needs care |
| `/Applications/Microsoft Edge.app/Contents/Frameworks/*/Versions/*` | gap | 2 | Needs the engine: keep the current version. The app usually belongs to the user who installed it. Changing a signed app needs care |
| `~/Applications/Microsoft Edge.app/Contents/Frameworks/*/Versions/*` | gap | 2 | Needs the engine: keep the current version. The app usually belongs to the user who installed it. Changing a signed app needs care |
| `~/Library/Application Support/Microsoft/EdgeUpdater/apps/msedge-stable/<version>` | gap | 2 | Needs the engine: keep the newest version |
| `/Applications/Brave Browser.app/Contents/Frameworks/*/Versions/*` | gap | 2 | Needs the engine: keep the current version. The app usually belongs to the user who installed it. Changing a signed app needs care |
| `~/Applications/Brave Browser.app/Contents/Frameworks/*/Versions/*` | gap | 2 | Needs the engine: keep the current version. The app usually belongs to the user who installed it. Changing a signed app needs care |
| `~/Library/Caches/com.apple.Safari/*` | `browser.safari.cache` | 3 | Shown with its size. The user empties it in Safari |
| `~/Library/Caches/Google/Chrome/*` | partly `browser.chrome.cache` | 1 | Missing: anything but `Cache` and `Code Cache` of each profile |
| `~/Library/Application Support/Google/Chrome/*/Application Cache/*` | gap | 4 | Blocked: `~/Library/Application Support/Google/Chrome`. Chrome app cache |
| `~/Library/Application Support/Google/Chrome/*/Code Cache/*` | gap | 4 | Blocked: `~/Library/Application Support/Google/Chrome`. Chrome code cache |
| `~/Library/Application Support/Google/Chrome/*/GPUCache/*` | gap | 4 | Blocked: `~/Library/Application Support/Google/Chrome`. Chrome GPU cache |
| `~/Library/Application Support/Google/Chrome/*/DawnCache/*` | gap | 4 | Blocked: `~/Library/Application Support/Google/Chrome`. Chrome Dawn cache |
| `~/Library/Application Support/Google/Chrome/*/GrShaderCache/*` | gap | 4 | Blocked: `~/Library/Application Support/Google/Chrome`. Chrome GR shader cache |
| `~/Library/Application Support/Google/Chrome/*/GraphiteDawnCache/*` | gap | 4 | Blocked: `~/Library/Application Support/Google/Chrome`. Chrome Graphite Dawn cache |
| `~/Library/Application Support/Google/Chrome/component_crx_cache/*` | gap | 4 | Blocked: `~/Library/Application Support/Google/Chrome`. Chrome component CRX cache. Downloaded installers of extensions, not the extensions |
| `~/Library/Application Support/Google/Chrome/ShaderCache/*` | gap | 4 | Blocked: `~/Library/Application Support/Google/Chrome`. Chrome shader cache |
| `~/Library/Application Support/Google/Chrome/GrShaderCache/*` | gap | 4 | Blocked: `~/Library/Application Support/Google/Chrome`. Chrome GR shader cache |
| `~/Library/Application Support/Google/Chrome/GraphiteDawnCache/*` | gap | 4 | Blocked: `~/Library/Application Support/Google/Chrome`. Chrome Dawn cache |
| `~/Library/Application Support/Google/Chrome/Crashpad/completed/*` | gap | 4 | Blocked: `~/Library/Application Support/Google/Chrome`. Chrome crash reports that were sent |
| `~/Library/Application Support/Google/GoogleUpdater/crx_cache/*` | gap | 1 | GoogleUpdater CRX cache. Downloaded installers of extensions, not the extensions |
| `~/Library/Application Support/Google/GoogleUpdater/*.old` | gap | 1 | GoogleUpdater old files |
| `~/Library/Caches/Chromium/*` | gap | 1 | Chromium cache |
| `~/.cache/puppeteer/*` | `system.protected_caches` | 4 | Test tools run these browsers |
| `~/Library/Caches/com.microsoft.edgemac/*` | gap | 1 | Edge cache. `browser.edge.cache` has the pages in `~/Library/Caches/Microsoft Edge`, but not this folder |
| `~/Library/Caches/company.thebrowser.Browser/*` | gap | 1 | Arc cache. `browser.arc.cache` has the pages in `~/Library/Caches/Arc`, but not this folder |
| `~/Library/Application Support/Arc/*/Code Cache/*` | gap | 4 | Blocked: `~/Library/Application Support/Arc`. Arc code cache |
| `~/Library/Application Support/Arc/*/GPUCache/*` | gap | 4 | Blocked: `~/Library/Application Support/Arc`. Arc GPU cache |
| `~/Library/Application Support/Arc/*/DawnCache/*` | gap | 4 | Blocked: `~/Library/Application Support/Arc`. Arc Dawn cache |
| `~/Library/Application Support/Arc/*/GrShaderCache/*` | gap | 4 | Blocked: `~/Library/Application Support/Arc`. Arc GR shader cache |
| `~/Library/Application Support/Arc/*/GraphiteDawnCache/*` | gap | 4 | Blocked: `~/Library/Application Support/Arc`. Arc Graphite Dawn cache |
| `~/Library/Application Support/Arc/ShaderCache/*` | gap | 4 | Blocked: `~/Library/Application Support/Arc`. Arc shader cache |
| `~/Library/Application Support/Arc/GrShaderCache/*` | gap | 4 | Blocked: `~/Library/Application Support/Arc`. Arc GR shader cache |
| `~/Library/Application Support/Arc/GraphiteDawnCache/*` | gap | 4 | Blocked: `~/Library/Application Support/Arc`. Arc Dawn cache |
| `~/Library/Application Support/Arc/Crashpad/completed/*` | gap | 4 | Blocked: `~/Library/Application Support/Arc`. Arc crash reports that were sent |
| `~/Library/Application Support/Arc/User Data/*/Code Cache/*` | gap | 4 | Blocked: `~/Library/Application Support/Arc`. Arc code cache |
| `~/Library/Application Support/Arc/User Data/*/GPUCache/*` | gap | 4 | Blocked: `~/Library/Application Support/Arc`. Arc GPU cache |
| `~/Library/Application Support/Arc/User Data/*/DawnCache/*` | gap | 4 | Blocked: `~/Library/Application Support/Arc`. Arc Dawn cache |
| `~/Library/Application Support/Arc/User Data/*/GrShaderCache/*` | gap | 4 | Blocked: `~/Library/Application Support/Arc`. Arc GR shader cache |
| `~/Library/Application Support/Arc/User Data/*/GraphiteDawnCache/*` | gap | 4 | Blocked: `~/Library/Application Support/Arc`. Arc Graphite Dawn cache |
| `~/Library/Application Support/Arc/User Data/ShaderCache/*` | gap | 4 | Blocked: `~/Library/Application Support/Arc`. Arc shader cache |
| `~/Library/Application Support/Arc/User Data/GrShaderCache/*` | gap | 4 | Blocked: `~/Library/Application Support/Arc`. Arc GR shader cache |
| `~/Library/Application Support/Arc/User Data/GraphiteDawnCache/*` | gap | 4 | Blocked: `~/Library/Application Support/Arc`. Arc Dawn cache |
| `~/Library/Application Support/Arc/User Data/component_crx_cache/*` | gap | 4 | Blocked: `~/Library/Application Support/Arc`. Arc component CRX cache. Downloaded installers of extensions, not the extensions |
| `~/Library/Application Support/Arc/User Data/extensions_crx_cache/*` | gap | 4 | Blocked: `~/Library/Application Support/Arc`. Arc extensions CRX cache. Downloaded installers of extensions, not the extensions |
| `~/Library/Application Support/Arc/User Data/Crashpad/completed/*` | gap | 4 | Blocked: `~/Library/Application Support/Arc`. Arc crash reports that were sent |
| `~/Library/Caches/company.thebrowser.dia/*` | gap | 1 | Dia cache |
| `~/Library/Caches/BraveSoftware/Brave-Browser/*` | partly `browser.brave.cache` | 1 | Missing: anything but `Cache` and `Code Cache` of each profile |
| `~/Library/Application Support/BraveSoftware/Brave-Browser/*/Application Cache/*` | gap | 4 | Blocked: `~/Library/Application Support/BraveSoftware`. Brave app cache |
| `~/Library/Application Support/BraveSoftware/Brave-Browser/*/Code Cache/*` | gap | 4 | Blocked: `~/Library/Application Support/BraveSoftware`. Brave code cache |
| `~/Library/Application Support/BraveSoftware/Brave-Browser/*/GPUCache/*` | gap | 4 | Blocked: `~/Library/Application Support/BraveSoftware`. Brave GPU cache |
| `~/Library/Application Support/BraveSoftware/Brave-Browser/*/DawnCache/*` | gap | 4 | Blocked: `~/Library/Application Support/BraveSoftware`. Brave Dawn cache |
| `~/Library/Application Support/BraveSoftware/Brave-Browser/*/GrShaderCache/*` | gap | 4 | Blocked: `~/Library/Application Support/BraveSoftware`. Brave GR shader cache |
| `~/Library/Application Support/BraveSoftware/Brave-Browser/*/GraphiteDawnCache/*` | gap | 4 | Blocked: `~/Library/Application Support/BraveSoftware`. Brave Graphite Dawn cache |
| `~/Library/Application Support/BraveSoftware/Brave-Browser/component_crx_cache/*` | gap | 4 | Blocked: `~/Library/Application Support/BraveSoftware`. Brave component CRX cache. Downloaded installers of extensions, not the extensions |
| `~/Library/Application Support/BraveSoftware/Brave-Browser/ShaderCache/*` | gap | 4 | Blocked: `~/Library/Application Support/BraveSoftware`. Brave shader cache |
| `~/Library/Application Support/BraveSoftware/Brave-Browser/GrShaderCache/*` | gap | 4 | Blocked: `~/Library/Application Support/BraveSoftware`. Brave GR shader cache |
| `~/Library/Application Support/BraveSoftware/Brave-Browser/GraphiteDawnCache/*` | gap | 4 | Blocked: `~/Library/Application Support/BraveSoftware`. Brave Dawn cache |
| `~/Library/Application Support/BraveSoftware/Brave-Browser/Crashpad/completed/*` | gap | 4 | Blocked: `~/Library/Application Support/BraveSoftware`. Brave crash reports that were sent |
| `~/Library/Caches/net.imput.helium/*` | gap | 1 | Helium cache |
| `~/Library/Application Support/net.imput.helium/*/GPUCache/*` | gap | 1 | Helium GPU cache. The rest of the folder is a browser profile, so name it in `never_touch` |
| `~/Library/Application Support/net.imput.helium/component_crx_cache/*` | gap | 1 | Helium component cache. Downloaded installers of extensions, not the extensions. The rest of the folder is a browser profile, so name it in `never_touch` |
| `~/Library/Application Support/net.imput.helium/extensions_crx_cache/*` | gap | 1 | Helium extensions cache. Downloaded installers of extensions, not the extensions. The rest of the folder is a browser profile, so name it in `never_touch` |
| `~/Library/Application Support/net.imput.helium/GrShaderCache/*` | gap | 1 | Helium shader cache. The rest of the folder is a browser profile, so name it in `never_touch` |
| `~/Library/Application Support/net.imput.helium/GraphiteDawnCache/*` | gap | 1 | Helium Dawn cache. The rest of the folder is a browser profile, so name it in `never_touch` |
| `~/Library/Application Support/net.imput.helium/ShaderCache/*` | gap | 1 | Helium shader cache. The rest of the folder is a browser profile, so name it in `never_touch` |
| `~/Library/Application Support/net.imput.helium/*/Application Cache/*` | gap | 1 | Helium app cache. The rest of the folder is a browser profile, so name it in `never_touch` |
| `~/Library/Caches/Yandex/YandexBrowser/*` | gap | 1 | Yandex cache |
| `~/Library/Application Support/Yandex/YandexBrowser/ShaderCache/*` | gap | 1 | Yandex shader cache. The rest of the folder is a browser profile, so name it in `never_touch` |
| `~/Library/Application Support/Yandex/YandexBrowser/GrShaderCache/*` | gap | 1 | Yandex GR shader cache. The rest of the folder is a browser profile, so name it in `never_touch` |
| `~/Library/Application Support/Yandex/YandexBrowser/GraphiteDawnCache/*` | gap | 1 | Yandex Dawn cache. The rest of the folder is a browser profile, so name it in `never_touch` |
| `~/Library/Application Support/Yandex/YandexBrowser/*/GPUCache/*` | gap | 1 | Yandex GPU cache. The rest of the folder is a browser profile, so name it in `never_touch` |
| `~/Library/Caches/Firefox/*` | partly `browser.firefox.cache` | 1 | Missing: anything but `cache2` and `startupCache` of each profile |
| `~/Library/Caches/com.operasoftware.Opera/*` | gap | 1 | Opera cache |
| `~/Library/Caches/com.vivaldi.Vivaldi/*` | gap | 1 | Vivaldi cache |
| `~/Library/Application Support/Vivaldi/*/Code Cache/*` | gap | 4 | Blocked: `~/Library/Application Support/Vivaldi`. Vivaldi code cache |
| `~/Library/Application Support/Vivaldi/*/GPUCache/*` | gap | 4 | Blocked: `~/Library/Application Support/Vivaldi`. Vivaldi GPU cache |
| `~/Library/Application Support/Vivaldi/*/DawnCache/*` | gap | 4 | Blocked: `~/Library/Application Support/Vivaldi`. Vivaldi Dawn cache |
| `~/Library/Application Support/Vivaldi/*/GrShaderCache/*` | gap | 4 | Blocked: `~/Library/Application Support/Vivaldi`. Vivaldi GR shader cache |
| `~/Library/Application Support/Vivaldi/*/GraphiteDawnCache/*` | gap | 4 | Blocked: `~/Library/Application Support/Vivaldi`. Vivaldi Graphite Dawn cache |
| `~/Library/Application Support/Vivaldi/ShaderCache/*` | gap | 4 | Blocked: `~/Library/Application Support/Vivaldi`. Vivaldi shader cache |
| `~/Library/Application Support/Vivaldi/GrShaderCache/*` | gap | 4 | Blocked: `~/Library/Application Support/Vivaldi`. Vivaldi GR shader cache |
| `~/Library/Application Support/Vivaldi/GraphiteDawnCache/*` | gap | 4 | Blocked: `~/Library/Application Support/Vivaldi`. Vivaldi Dawn cache |
| `~/Library/Application Support/Vivaldi/Crashpad/completed/*` | gap | 4 | Blocked: `~/Library/Application Support/Vivaldi`. Vivaldi crash reports that were sent |
| `~/Library/Caches/Comet/*` | gap | 1 | Comet cache |
| `~/Library/Caches/com.kagi.kagimacOS/*` | gap | 1 | Orion cache |
| `~/Library/Caches/zen/*` | gap | 1 | Zen cache |
| `~/Library/Application Support/Firefox/Profiles/*/cache2/*` | gap | 4 | Blocked: `~/Library/Application Support/Firefox`. Firefox profile cache |
| `~/Library/Caches/com.tencent.QQBrowser3/*` | gap | 1 | QQ Browser cache |
| `~/Library/Application Support/QQBrowser3/*/Code Cache/*` | gap | 1 | QQ Browser code cache. The rest of the folder is a browser profile, so name it in `never_touch` |
| `~/Library/Application Support/QQBrowser3/*/GPUCache/*` | gap | 1 | QQ Browser GPU cache. The rest of the folder is a browser profile, so name it in `never_touch` |
| `~/Library/Application Support/QQBrowser3/ShaderCache/*` | gap | 1 | QQ Browser shader cache. The rest of the folder is a browser profile, so name it in `never_touch` |
| `~/Library/Application Support/QQBrowser3/GrShaderCache/*` | gap | 1 | QQ Browser GR shader cache. The rest of the folder is a browser profile, so name it in `never_touch` |
| `~/Library/Application Support/QQBrowser3/GraphiteDawnCache/*` | gap | 1 | QQ Browser Dawn cache. The rest of the folder is a browser profile, so name it in `never_touch` |
| `~/Library/Application Support/QQBrowser3/component_crx_cache/*` | gap | 1 | QQ Browser component cache. Downloaded installers of extensions, not the extensions. The rest of the folder is a browser profile, so name it in `never_touch` |
| `~/Library/Application Support/QQBrowser3/Crashpad/completed/*` | gap | 1 | QQ Browser crash reports that were sent. The rest of the folder is a browser profile, so name it in `never_touch` |
| `~/Library/Application Support/Google/Chrome/*/Service Worker/CacheStorage/*` | gap | 4 | Blocked: `~/Library/Application Support/Google/Chrome`. Offline data of websites. Some websites keep work in it |
| `~/Library/Application Support/Arc/*/Service Worker/CacheStorage/*` | gap | 4 | Blocked: `~/Library/Application Support/Arc`. Offline data of websites. Some websites keep work in it |
| `~/Library/Application Support/Arc/User Data/*/Service Worker/CacheStorage/*` | gap | 4 | Blocked: `~/Library/Application Support/Arc`. Offline data of websites. Some websites keep work in it |
| `~/Library/Application Support/BraveSoftware/Brave-Browser/*/Service Worker/CacheStorage/*` | gap | 4 | Blocked: `~/Library/Application Support/BraveSoftware`. Offline data of websites. Some websites keep work in it |
| `~/Library/Application Support/Vivaldi/*/Service Worker/CacheStorage/*` | gap | 4 | Blocked: `~/Library/Application Support/Vivaldi`. Offline data of websites. Some websites keep work in it |

## Purge

From `purge_shared.sh`, `project.sh`, `caches.sh` and `bin/purge.sh`: build artifacts in the user's projects. Mole looks in `~/www`, `~/dev`, `~/Projects`, `~/GitHub`, `~/Code`, `~/Workspace`, `~/Repos`, `~/Development` and `~/Library/CloudStorage`, and in folders with a project file in the home folder.

| Mole target | Sweep | Tier | Note |
|---|---|---|---|
| `<project>/**/.next/cache/*` | gap | 2 | Planned: `sweep purge` (P3-06), so not for a rule. Smaller than all of `.next`, and enough while the project is in use |
| `<project>/**/__pycache__` | gap | 2 | Planned: `sweep purge` (P3-06), so not for a rule. Not inside of a virtual environment |
| `<project>/**/.dart_tool` | gap | 2 | Planned: `sweep purge` (P3-06), so not for a rule. Next to a `pubspec.yaml` |
| `<project>/**/build` | gap | 2 | Planned: `sweep purge` (P3-06), so not for a rule. Only next to a project file. Some projects keep their own scripts in a folder of this name |
| `<project>/**/node_modules` | gap | 2 | Planned: `sweep purge` (P3-06), so not for a rule. Next to a `package.json` |
| `<project>/**/target` | gap | 2 | Planned: `sweep purge` (P3-06), so not for a rule. Next to a `Cargo.toml` or `pom.xml` |
| `<project>/**/dist` | gap | 2 | Planned: `sweep purge` (P3-06), so not for a rule. Only next to a project file. May be under version control |
| `<project>/**/venv` | gap | 2 | Planned: `sweep purge` (P3-06), so not for a rule. Only with a `pyvenv.cfg` in it |
| `<project>/**/.venv` | gap | 2 | Planned: `sweep purge` (P3-06), so not for a rule. Only with a `pyvenv.cfg` in it |
| `<project>/**/.pytest_cache` | gap | 2 | Planned: `sweep purge` (P3-06), so not for a rule |
| `<project>/**/.mypy_cache` | gap | 2 | Planned: `sweep purge` (P3-06), so not for a rule |
| `<project>/**/.tox` | gap | 2 | Planned: `sweep purge` (P3-06), so not for a rule |
| `<project>/**/.nox` | gap | 2 | Planned: `sweep purge` (P3-06), so not for a rule |
| `<project>/**/.ruff_cache` | gap | 2 | Planned: `sweep purge` (P3-06), so not for a rule |
| `<project>/**/.gradle` | gap | 2 | Planned: `sweep purge` (P3-06), so not for a rule. Of a project, never `~/.gradle` |
| `<project>/**/.next` | gap | 2 | Planned: `sweep purge` (P3-06), so not for a rule |
| `<project>/**/.nuxt` | gap | 2 | Planned: `sweep purge` (P3-06), so not for a rule |
| `<project>/**/.output` | gap | 2 | Planned: `sweep purge` (P3-06), so not for a rule. Only next to a `package.json` |
| `<project>/**/vendor` | gap | 2 | Planned: `sweep purge` (P3-06), so not for a rule. Only next to a `composer.json`. Go and Rails projects keep it under version control |
| `<project>/**/bin` | gap | 2 | Planned: `sweep purge` (P3-06), so not for a rule. Only next to a .NET project file, and with `Debug` or `Release` in it |
| `<project>/**/obj` | gap | 2 | Planned: `sweep purge` (P3-06), so not for a rule. Only next to a .NET project file |
| `<project>/**/.turbo` | gap | 2 | Planned: `sweep purge` (P3-06), so not for a rule |
| `<project>/**/.parcel-cache` | gap | 2 | Planned: `sweep purge` (P3-06), so not for a rule |
| `<project>/**/.zig-cache` | gap | 2 | Planned: `sweep purge` (P3-06), so not for a rule |
| `<project>/**/zig-out` | gap | 2 | Planned: `sweep purge` (P3-06), so not for a rule. Next to a `build.zig` |
| `<project>/**/.angular` | gap | 2 | Planned: `sweep purge` (P3-06), so not for a rule |
| `<project>/**/.svelte-kit` | gap | 2 | Planned: `sweep purge` (P3-06), so not for a rule |
| `<project>/**/.astro` | gap | 2 | Planned: `sweep purge` (P3-06), so not for a rule |
| `<project>/**/coverage` | gap | 2 | Planned: `sweep purge` (P3-06), so not for a rule. Only next to a project file. May be source code |
| `<project>/**/DerivedData` | gap | 2 | Planned: `sweep purge` (P3-06), so not for a rule. Of a project, never the one of Xcode |
| `<project>/**/Pods` | gap | 2 | Planned: `sweep purge` (P3-06), so not for a rule. Next to a `Podfile`. May be under version control |
| `<project>/**/.cxx` | gap | 2 | Planned: `sweep purge` (P3-06), so not for a rule. Next to a `build.gradle` |
| `<project>/**/.expo` | gap | 2 | Planned: `sweep purge` (P3-06), so not for a rule. Of a project, never `~/.expo` |
| `<project>/**/.build` | gap | 2 | Planned: `sweep purge` (P3-06), so not for a rule. Next to a `Package.swift` |
| `<project>/**/<folder with CACHEDIR.TAG>` | gap | 2 | Planned: `sweep purge` (P3-06), so not for a rule. Tools mark their caches with this file. Check its first line |

## Installers

From `bin/installer.sh`: disk images, packages and archives, two levels deep. A zip counts only with an app or installer in it.

| Mole target | Sweep | Tier | Note |
|---|---|---|---|
| `~/Downloads/**/*.{dmg,pkg,mpkg,iso,xip,zip}` | gap | 2 | Needs a finder for installers. `sweep large` with `--pick` moves single files. Not while an image is mounted |
| `~/Desktop/**/*.{dmg,pkg,mpkg,iso,xip,zip}` | gap | 2 | Blocked: `~/Desktop` and `~/Documents`, for rules. `sweep large` with `--pick` moves single files. Needs a finder for installers. |
| `~/Documents/**/*.{dmg,pkg,mpkg,iso,xip,zip}` | gap | 2 | Blocked: `~/Desktop` and `~/Documents`, for rules. `sweep large` with `--pick` moves single files. Needs a finder for installers. |
| `~/Public/**/*.{dmg,pkg,mpkg,iso,xip,zip}` | gap | 2 | Needs a finder for installers. Others in the network may use it |
| `~/Library/Downloads/**/*.{dmg,pkg,mpkg,iso,xip,zip}` | gap | 2 | Needs a finder for installers. Received files, so only installers |
| `/Users/Shared/**/*.{dmg,pkg,mpkg,iso,xip,zip}` | gap | 3 | Blocked: folders outside of the home folder that belong to users. Others may need the file, so only show it |
| `/Users/Shared/Downloads/**/*.{dmg,pkg,mpkg,iso,xip,zip}` | gap | 3 | Blocked: folders outside of the home folder that belong to users. Others may need the file, so only show it |
| `~/Library/Caches/Homebrew/**/*.{dmg,pkg,mpkg,iso,xip,zip}` | `homebrew.cache` | 1 | `brew cleanup` empties the folder |
| `~/Library/Mobile Documents/com~apple~CloudDocs/Downloads/**/*.{dmg,pkg,mpkg,iso,xip,zip}` | gap | 4 | Blocked: `~/Library/Mobile Documents`. iCloud would remove the file from other devices too |
| `~/Library/Containers/com.apple.mail/Data/Library/Mail Downloads/**/*.{dmg,pkg,mpkg,iso,xip,zip}` | gap | 4 | Blocked: `~/Library/Containers/com.apple.mail`. See the row in User |
| `~/Library/Application Support/Telegram Desktop/**/*.{dmg,pkg,mpkg,iso,xip,zip}` | gap | 2 | Needs a finder for installers. Received files, so only installers |
| `~/Downloads/Telegram Desktop/**/*.{dmg,pkg,mpkg,iso,xip,zip}` | gap | 2 | Needs a finder for installers. Received files, so only installers |

## Optimize

From `lib/optimize/tasks.sh`, `lib/optimize/maintenance.sh` and `bin/optimize.sh`. Most of it repairs something and frees no space.

| Mole target | Sweep | Tier | Note |
|---|---|---|---|
| `dscacheutil -flushcache` | gap | 2 | Not a cleanup, and frees nothing. A new command, and flushing completely needs an administrator |
| `killall -HUP mDNSResponder` | gap | 2 | Not a cleanup, and frees nothing. Second half of flushing the DNS cache. Needs an administrator |
| `qlmanage -r cache` | partly `sweep privacy` | 1 | Shows the size and the command. Missing: running it |
| `~/Library/Caches/com.apple.iconservices.store` | gap | 1 | Icon cache. Built again at once |
| `~/Library/Caches/com.apple.iconservices` | gap | 1 | Icon cache. Built again at once |
| `~/Library/Saved Application State/**/*.savedState` | gap | 2 | Windows that apps open again, after 30 days. See `~/Library/Saved Application State/*` |
| `~/Library/Preferences/com.apple.LaunchServices.QuarantineEventsV2` | `privacy.download_history` | 3 | `sweep privacy` moves the file to the Trash if the user asks. Mole empties it |
| `~/Library/Mail/V*/MailData/Envelope Index*` | gap | 4 | Blocked: `~/Library/Mail`. A live database, which Mole makes smaller with `VACUUM` |
| `~/Library/Messages/chat.db` | gap | 4 | Blocked: `~/Library/Messages`. A live database, which Mole makes smaller with `VACUUM` |
| `~/Library/Safari/History.db` | gap | 4 | Blocked: `~/Library/Safari`. A live database, which Mole makes smaller with `VACUUM` |
| `~/Library/Safari/TopSites.db` | gap | 4 | Blocked: `~/Library/Safari`. A live database, which Mole makes smaller with `VACUUM` |
| `lsregister -gc` | gap | 2 | Not a cleanup, and frees nothing. Repairs "Open with" |
| `lsregister -r -f -domain local -domain user -domain system` | gap | 2 | Not a cleanup, and frees nothing. Repairs "Open with", takes minutes |
| `purge` | partly `sweep mem` | 2 | `sweep mem free` ends idle processes. Missing: `purge` itself, which needs an administrator |
| `route -n flush` | gap | 4 | Not a cleanup, and frees nothing. Can cut connections. Needs an administrator |
| `arp -a -d` | gap | 4 | Not a cleanup, and frees nothing. Can cut connections. Needs an administrator |
| `diskutil resetUserPermissions / <user>` | gap | 4 | Not a cleanup, and frees nothing. Changes permissions in the whole home folder. Needs an administrator |
| `mdutil -E /` | gap | 4 | Not a cleanup, and frees nothing. Builds the search index again, which takes hours. Only to repair it. Needs an administrator |
| `defaults write com.apple.spotlight EnabledPreferenceRules` | gap | 4 | Not a cleanup, and frees nothing. Changes settings |
| `killall Dock` | gap | 2 | Not a cleanup, and frees nothing. Restarts the Dock |
| `defaults write com.apple.desktopservices DSDontWrite{Network,USB}Stores` | gap | 4 | Not a cleanup, and frees nothing. Changes settings |
| `~/Library/LaunchAgents/*.plist (program is gone)` | `sweep uninstall` | 2 | With `--orphans`. `sweep audit` shows it too |
| `periodic daily weekly monthly` | gap | 4 | Not a cleanup, and frees nothing. macOS 26 does not have it any more |
| `~/Library/Application Support/com.apple.sharedfilelist/**/*.{sfl2,sfl3} (damaged)` | gap | 3 | Not a cleanup, and frees nothing. Finder favourites and recent items. Show it, do not remove it |
| `$DARWIN_USER_DIR/com.apple.notificationcenter/db2/db` | gap | 4 | Blocked: `/var/folders`. A live database, and writing into it is not a cleanup |
| `diskutil verifyVolume /` | gap | 4 | Not a cleanup, and frees nothing. Mole has it off by default, because it can freeze the Mac |
| `~/Library/Application Support/Knowledge/knowledgeC.db` | gap | 4 | A live database of macOS. Mole deletes its write-ahead log, which can damage it. Never |
| `login items (app is gone)` | `sweep audit` | 3 | Mole only shows it |
| `~/Library/Preferences/*.plist (damaged)` | gap | 3 | Not a cleanup, and frees nothing. A file that cannot be read is not proof that it is useless. Show it, do not remove it |
| `~/Library/Preferences/ByHost/**/*.plist (damaged)` | gap | 3 | Not a cleanup, and frees nothing. A file that cannot be read is not proof that it is useless. Show it, do not remove it |

## Audit requirements

The second list. What each of them means is in [skill-categories.md](reference/skill-categories.md).

## 1. Measure

| Requirement | Sweep | Tier | Note |
|---|---|---|---|
| Free space of the disk | `sweep stats` | - | `sweep scan` does not show it |
| Sizes of the home folder, `~/Library`, `/Library`, `/private/var` and the folders of developer tools | partly `sweep lens` | - | One folder at a time. Missing: one overview of all of them |
| Look into large folders without counting anything twice | `sweep lens` | - | Clones and hard links count once |
| Say what macOS calls "System Data" | gap | - | It is a label for what fits nowhere else, not a folder. Explain it with the largest known parts |

## 2. Snapshots

| Requirement | Sweep | Tier | Note |
|---|---|---|---|
| List local Time Machine snapshots | gap | 3 | `tmutil listlocalsnapshots /` as a question in `tool.rs`, or the file system's own list |
| List snapshots of macOS updates apart from those | gap | 4 | Named `com.apple.os.update-...`. Never suggest to delete them |
| Deleting a Time Machine snapshot as a decision of its own | gap | 3 | Not part of any cleanup. macOS deletes them itself after a day, or when space runs out |

## 3. Browsers

| Requirement | Sweep | Tier | Note |
|---|---|---|---|
| Caches of pages and code by profile: Chrome, Brave, Edge, Arc, Firefox | `browser.chrome.cache`, `browser.brave.cache`, `browser.edge.cache`, `browser.arc.cache`, `browser.firefox.cache` | 1 | |
| Safari's cache | `browser.safari.cache` | 3 | Shown with its size. The user empties it in Safari |
| Caches for graphics and website icons in the profile | gap | 4 | Blocked: browser profiles. Harmless in themselves, so a read-only size by profile is enough |
| Offline data, IndexedDB and local storage, by website | gap | 3 | Needs a read-only view and the consent of `--read-profiles`. Show who owns it, for example a video service |
| Extensions and the data they store | partly `sweep extensions` | - | Shows both sizes together. Missing: apart from each other, and a warning for wallets and download managers |
| History and cookies | `sweep privacy` | - | Only sizes, and only if the user agrees |
| Saved passwords and open sessions | gap | 4 | Blocked: browser profiles. Say that they stay |

## 4. Package stores

| Requirement | Sweep | Tier | Note |
|---|---|---|---|
| Stores that their own tool empties: Homebrew, npm, pip, Go builds | `homebrew.cache`, `npm.cache`, `pip.cache`, `go.build_cache` | 1 | |
| pnpm's store | `pnpm.store` | 2 | `pnpm store prune` keeps what projects use |
| Stores without a good command: Cargo, Yarn 1 | `cargo.registry`, `yarn.cache` | 1 | To the Trash |
| Gradle's downloads | `gradle.caches` | 2 | |
| uv, bun, Corepack, mise, conda, Go modules, Maven, NuGet and others | gap | 2 | The rows are in Developer |
| Runtimes and tool versions, apart from the stores | partly `gradle.wrapper_dists` | 2 | Missing: Rust toolchains, Node, Python and Ruby versions, conda environments, Android NDKs. Each is a choice of its own |
| Installed packages in projects, apart from the stores | gap | 2 | Planned: `sweep purge` (P3-06) |

## 5. Build outputs

| Requirement | Sweep | Tier | Note |
|---|---|---|---|
| Results of builds in Xcode | `xcode.derived_data` | 1 | |
| Search indexes of JetBrains IDEs | `jetbrains.caches` | 1 | |
| Build folders in projects | gap | 2 | Planned: `sweep purge` (P3-06) |
| Release archives and debug symbols stay | `xcode.archives` | 3 | Review only |
| Debug symbols of connected devices | gap | 2 | The `DeviceSupport` rows are in Developer |

## 6. Docker

| Requirement | Sweep | Tier | Note |
|---|---|---|---|
| Build cache | `docker.build_cache` | 2 | `docker builder prune` |
| Images, containers and volumes, each with its size | gap | 3 | `docker system df` as a question in `tool.rs`. An unused volume may hold a database. Never `docker system prune` |
| The virtual disk stays | `docker.vm_disk` | 4 | Shown with its size |
| Caches and logs of the app itself | `docker.desktop_cache`, `docker.desktop_logs` | 1 | |
| The disks of OrbStack, Colima, Lima and Podman stay | gap | 4 | Like `docker.vm_disk` |

## 7. Simulators

| Requirement | Sweep | Tier | Note |
|---|---|---|---|
| Downloaded runtimes, and which are in use | gap | 2 | `simctl runtime list -j` as a question in `tool.rs`. Ask which versions the user tests on |
| Simulators whose runtime is gone | `xcode.unavailable_simulators` | 2 | |
| Caches that Xcode makes for simulators | `simulator.caches` | 1 | |
| Caches of apps in simulators | `simulator.app_caches` | 2 | |
| Data in each simulator | gap | 3 | By device, with its name and when it was last used |
| Booted simulators | `sweep mem` | - | They count as in use |

## 8. Updaters

| Requirement | Sweep | Tier | Note |
|---|---|---|---|
| Installed and newest version of each app | `sweep updates` | - | |
| Downloads of updates that are installed by now | gap | 2 | Compare the version in the download with the installed one. `EdgeUpdater` in Browsers is one of them |
| Updates that are about to be installed stay | gap | 4 | Sparkle, Squirrel (`ShipIt`), Google's and Microsoft's updaters. If in doubt, it is one |

## 9. Startup items

| Requirement | Sweep | Tier | Note |
|---|---|---|---|
| Login items, launch agents and daemons of the user and the system | `sweep audit` | - | From the files. An item that is not loaded can still be needed |
| Removing a definition is something else than uninstalling | partly `sweep uninstall` | - | Removes launch agents whose program is gone. Missing: turning one off that still works |

## 10. App leftovers

| Requirement | Sweep | Tier | Note |
|---|---|---|---|
| Files of apps that are gone | partly `sweep uninstall` | - | `--orphans` compares bundle ids with installed apps and Launch Services. Missing: command line tools and running processes |
| Data of old versions that may be the only copy | `jetbrains.old_versions` | 3 | Review only |

## 11. In use

| Requirement | Sweep | Tier | Note |
|---|---|---|---|
| Open files and running programs before anything moves | `sweep clean` | - | Checked again right before each move. Not knowing counts as in use |
| Who uses it: program, parent, working folder, ports | partly `sweep mem` | - | For development servers. Missing: the same for a file or folder in `sweep scan` |

## 12. Personal media and cloud

| Requirement | Sweep | Tier | Note |
|---|---|---|---|
| Photos, Photo Booth and other libraries, each by its name | gap | 3 | `sweep lens` has the sizes, but does not say what a library is. Never look inside to clean |
| Folders of cloud services, with the warning that deleting syncs | gap | 4 | Blocked: iCloud Drive, `~/Library/CloudStorage`, Dropbox. Tell files that are only online from those on the disk |
| The user's own large and duplicate files | `sweep large`, `sweep dupes` | 3 | One by one, picked by the user |
| Backups of iPhones and iPads | gap | 3 | `MobileSync/Backup` in User |
| Attachments in Mail and Messages | gap | 4 | Blocked. Show the sizes and the way in the app |
| Projects, databases and keys stay | gap | 4 | The path guard refuses keys. Missing: saying so for databases, such as those of Postgres |

## 13. Agent tools

| Requirement | Sweep | Tier | Note |
|---|---|---|---|
| Chats of Claude, Codex, Cursor and others | gap | 3 | For example `~/.claude/projects` and `~/.codex/sessions`. Often several GB, and nowhere else |
| Their databases | gap | 4 | Never one with a `-wal` or `-shm` file: it is open |
| Their caches and logs | partly `user.old_logs` | 1 | Only what is in `~/Library/Logs`. Missing: the `Cache` rows of Claude, Antigravity and Qoder in Developer |
| What they made for the user | gap | 3 | Pasted images, artifacts, worktrees |
| Their sign-ins | gap | 4 | Such as `~/.codex/auth.json`. Not on the deny list yet |
| Plugins and packages they run from | gap | 4 | `~/.claude/plugins`, `~/.cache/codex-runtimes` |
| Old versions of their programs | gap | 2 | Needs the engine: keep the one in use and the newest other one, which is the way back |
| Downloaded AI models | `huggingface.hub`, `lm_studio.models`, `ollama.models`, `sweep models` | 3 | One by one |

## 14. Output

| Requirement | Sweep | Tier | Note |
|---|---|---|---|
| Free space and the most important finding first | gap | - | At the top of `sweep scan` |
| A table by tier, the largest first | `sweep scan` | - | Within a tier it groups by category |
| Estimates are marked | `sweep scan` | - | "≥" if something could not be read, "≤" if the action may free less |
| Say that nothing was changed | `sweep scan` | - | The last line |

## Only in Sweep

Rules for things that are in neither list.

| Only in Sweep | Sweep | Tier | Note |
|---|---|---|---|
| What the user typed in zsh | `privacy.zsh_history` | 3 | `sweep privacy` moves it to the Trash if the user asks |
| What the user typed in bash | `privacy.bash_history` | 3 | The same |
| What the user typed in fish | `privacy.fish_history` | 3 | The same |
