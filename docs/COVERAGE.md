# Coverage

What Undust should find on a Mac, and whether it does. There are two lists:

1. Everything that **Mole V1.42.0** cleans or shows: [app caches](#app-caches), [developer](#developer), [user](#user), [system](#system), [browsers](#browsers), [purge](#purge), [installers](#installers) and [optimize](#optimize).
2. What a careful **audit** of a Mac looks at, by [category](#audit-requirements). The requirements are in [skill-categories.md](reference/skill-categories.md).

`undust coverage` counts the rows, and `undust coverage --gaps` lists what is missing.

**Credit:** the first list was made from the source of [Mole](https://github.com/tw93/mole/tree/V1.42.0) by tw93, Copyright (c) 2025 tw93, [MIT licence](../NOTICE). V1.42.0 is the last version we may use. Later ones are under the GPL: do not read them for this.

## How to read the tables

| Column | Meaning |
|---|---|
| Mole target | The path or command in Mole. `*` is one name and `**` any number of folders. `<...>` and the words in brackets stand for what Mole works out while it runs. A path ending in `/*` means what is in the folder, not the folder |
| Undust | The rules or commands that find it, `partly` in front of them if something is missing, `gap`, or `left out` if Undust refuses it on purpose and the note says why |
| Tier | Of the rule: 1 safest, 2 check first, 3 personal, 4 keep. For a gap it is a proposal, and `-` means that it has none. What is left out has 4 or `-` |
| Note | For a gap, what a rule has to look out for |

"Mapped" does not mean "cleaned". "Left out" is not a gap: somebody decided that Undust must not do it, for example because it changes settings, writes into a live database, or reads the whole disk for a few kB, and nothing in Undust can show it either. Undust never cleans tiers 3 and 4, and a rule may be stricter than Mole, for example about age.

Some notes start with words that tell which gaps need more than a rule file:

| Words | Meaning |
|---|---|
| Blocked | The path guard refuses the place, and that does not change. A rule of tier 1 to 3 is refused. One of tier 4 is accepted, but a scan then lists the place under "Found but not offered", without a size. Everything else needs a way of its own: `undust kept` has the sizes of what is left alone, and `undust large` moves single files |
| Needs the engine | A rule cannot say this yet, for example "all versions but the newest" |
| Needs an administrator | The place belongs to root, and no cleanup asks for a password. Only `undust optimize` runs a few commands of macOS with `sudo`. A rule with `requires_admin: true` shows it and cannot clean it |
| Planned | Somebody works on it |
| Not a cleanup | Repairs or settings. They free no space. `undust optimize` has those that are safe, and [OPTIMIZE.md](OPTIMIZE.md) says why the others are left out |

## How to keep it up to date

- **With a new rule,** replace `gap` in its rows by the rule's id in backticks, set its tier, and write in the note only what is still worth knowing. A rule for something that is in neither list goes to [Only in Undust](#only-in-undust).
- **Do not add or remove rows of the first list.** They come from Mole. [`scripts/mole-targets.py`](../scripts/mole-targets.py) gets the list from its source, and `scripts/mole-targets.py --check` compares it with this file. That goes online, so CI does not do it.
- **`cargo test -p undust-cli coverage` fails** if a rule or command does not exist, if a tier is not that of the rule, or if a rule is in no row.

Not in the first list: what is only a comment in Mole, such as the caches of CocoaPods and Flutter, its uninstaller, and the hints in `lib/clean/hints.sh`, which repeat other targets.

## App caches

From `app_caches.sh`, and the cloud, office and virtualization parts of `user.sh`. Nothing is offered while the app runs. An item with a sign-in or a local database of a web app in it (`Cookies`, `IndexedDB`, `Local Storage`) stays as a whole.

| Mole target | Undust | Tier | Note |
|---|---|---|---|
| `~/Library/Application Support/discord/Cache/*` | `discord.cache` | 1 | Also `Code Cache` and `GPUCache` |
| `~/Library/Application Support/legcord/Cache/*` | `legcord.cache` | 1 | Also `Code Cache` and `GPUCache` |
| `~/Library/Application Support/Slack/Cache/*` | `slack.cache` | 1 | Also `Code Cache` and `GPUCache` |
| `~/Library/Caches/us.zoom.xos/*` | `user.app_caches` | 1 | |
| `~/Library/Caches/com.tencent.xinWeChat/*` | `wechat.cache` | 1 | |
| `~/Library/Caches/ru.keepcoder.Telegram/*` | `telegram.cache` | 1 | |
| `~/Library/Caches/com.microsoft.teams2/*` | `teams.cache` | 1 | |
| `~/Library/Caches/net.whatsapp.WhatsApp/*` | `whatsapp.cache` | 1 | |
| `~/Library/Caches/com.skype.skype/*` | `skype.cache` | 1 | |
| `~/Library/Caches/com.tencent.meeting/*` | `tencent_meeting.cache` | 1 | |
| `~/Library/Caches/com.tencent.WeWorkMac/*` | `wecom.cache` | 1 | |
| `~/Library/Caches/com.tencent.qq/*` | `qq.cache` | 1 | |
| `~/Library/Caches/com.feishu.*/*` | `feishu.cache` | 1 | |
| `~/Library/Application Support/Microsoft/Teams/Cache/*` | `teams.cache` | 1 | |
| `~/Library/Application Support/Microsoft/Teams/Application Cache/*` | `teams.cache` | 1 | |
| `~/Library/Application Support/Microsoft/Teams/Code Cache/*` | `teams.cache` | 1 | |
| `~/Library/Application Support/Microsoft/Teams/GPUCache/*` | `teams.cache` | 1 | |
| `~/Library/Application Support/Microsoft/Teams/logs/*` | `teams.cache` | 1 | |
| `~/Library/Application Support/Microsoft/Teams/tmp/*` | `teams.cache` | 1 | |
| `~/Library/Caches/dd.work.exclusive4aliding/*` | `dingtalk.cache` | 1 | |
| `~/Library/Caches/com.alibaba.AliLang.osx/*` | `dingtalk.cache` | 1 | |
| `~/Library/Application Support/iDingTalk/log/*` | `dingtalk.cache` | 1 | |
| `~/Library/Application Support/iDingTalk/holmeslogs/*` | `dingtalk.cache` | 1 | |
| `~/Library/Caches/com.openai.chat/*` | `chatgpt.cache` | 1 | |
| `~/Library/Caches/com.anthropic.claudefordesktop/*` | `claude_desktop.cache` | 1 | |
| `~/Library/Logs/Claude/*` | `claude_desktop.cache` | 1 | |
| `~/Library/Caches/com.lmstudio.lmstudio/*` | `lm_studio.app_cache` | 1 | |
| `~/Library/Caches/com.bohemiancoding.sketch3/*` | `sketch.cache` | 1 | |
| `~/Library/Application Support/com.bohemiancoding.sketch3/cache/*` | `sketch.cache` | 1 | |
| `~/Library/Caches/Adobe/*` | `adobe.media_cache` | 1 | Not what InDesign keeps for recovery |
| `~/Library/Caches/com.adobe.*/*` | `adobe.app_caches` | 1 | Not while an Adobe app or Creative Cloud runs |
| `~/Library/Caches/com.figma.Desktop/*` | `figma.cache` | 1 | |
| `~/Library/Application Support/Adobe/Common/Media Cache Files/*` | `adobe.media_cache` | 1 | Not while an Adobe app runs |
| `~/Movies/**/*.fcpbundle/**/Render Files/High Quality Media` | partly `undust kept` | 4 | Only the size: the path guard refuses `~/Movies`. Final Cut Pro does it itself: File > Delete Generated Library Files. Missing: libraries more than one folder deep in `~/Movies` |
| `~/Movies/**/*.fcpbundle/**/Transcoded Media/Proxy Media` | partly `undust kept` | 4 | The same, with the render files |
| `~/Library/Caches/net.telestream.screenflow10/*` | `screenflow.cache` | 1 | |
| `~/Library/Caches/com.apple.FinalCut/*` | `final_cut.cache` | 1 | |
| `~/Library/Caches/com.blackmagic-design.DaVinciResolve/*` | `davinci_resolve.cache` | 1 | |
| `~/Movies/CacheClip/*` | `undust kept` | 4 | Only the size: the path guard refuses `~/Movies`. DaVinci Resolve does it itself: Playback > Delete Render Cache |
| `~/Library/Caches/com.adobe.PremierePro.*/*` | `adobe.app_caches` | 1 | Part of the row for `com.adobe.*` |
| `~/Library/Caches/org.blenderfoundation.blender/*` | `blender.cache` | 1 | |
| `~/Library/Caches/com.maxon.cinema4d/*` | `cinema4d.cache` | 1 | |
| `~/Library/Caches/com.autodesk.*/*` | `autodesk.cache` | 1 | |
| `~/Library/Caches/com.sketchup.*/*` | `sketchup.cache` | 1 | |
| `~/Library/Caches/com.tw93.MiaoYan/*` | `miaoyan.cache` | 1 | |
| `~/Library/Caches/com.klee.desktop/*` | `klee.cache` | 1 | |
| `~/Library/Caches/klee_desktop/*` | `klee.cache` | 1 | |
| `~/Library/Caches/com.orabrowser.app/*` | `browser.ora.cache` | 1 | |
| `~/Library/Caches/com.filo.client/*` | `filo.cache` | 1 | |
| `~/Library/Caches/com.flomoapp.mac/*` | `flomo.cache` | 1 | |
| `~/Library/Application Support/Quark/Cache/videoCache/*` | `quark.video_cache` | 1 | |
| `~/Library/Containers/com.ranchero.NetNewsWire-Evergreen/Data/Library/Caches/*` | `netnewswire.cache` | 1 | |
| `~/Library/Containers/com.ideasoncanvas.mindnode/Data/Library/Caches/*` | `mindnode.cache` | 1 | |
| `~/.cache/kaku/*` | `kaku.cache` | 1 | |
| `~/Library/Application Support/spacedrive/thumbnails/*` | `spacedrive.thumbnails` | 1 | |
| `~/Library/Containers/is.follow/Data/Library/Application Support/Folo/Cache/Cache_Data/*` | `folo.cache` | 1 | |
| `~/Library/Caches/com.spotify.client/*` | `spotify.cache` | 1 | Without `Storage` and `PersistentCache`, which can have offline music. Mole skips everything if there is any |
| `~/Library/Caches/com.apple.Music` | `apple_music.cache` | 1 | |
| `~/Library/Caches/com.apple.podcasts` | `podcasts.cache` | 1 | |
| `~/Library/Containers/com.apple.podcasts/Data/tmp/StreamedMedia` | `podcasts.cache` | 1 | |
| `~/Library/Containers/com.apple.podcasts/Data/tmp/*.heic` | `podcasts.temp_files` | 2 | |
| `~/Library/Containers/com.apple.podcasts/Data/tmp/*.img` | `podcasts.temp_files` | 2 | |
| `~/Library/Containers/com.apple.podcasts/Data/tmp/*CFNetworkDownload*.tmp` | `podcasts.temp_files` | 2 | |
| `~/Library/Caches/com.apple.TV/*` | `apple_tv.cache` | 1 | |
| `~/Library/Caches/tv.plex.player.desktop` | `plex.cache` | 1 | |
| `~/Library/Caches/com.netease.163music` | `netease_music.cache` | 1 | |
| `~/Library/Caches/com.tencent.QQMusic/*` | `qq_music.cache` | 1 | |
| `~/Library/Caches/com.tencent.QQMusicMac/*` | `qq_music.cache` | 1 | |
| `~/Library/Containers/com.tencent.QQMusicMac/Data/Library/Application Support/QQMusicMac/iRRCache/*` | `qq_music.cache` | 1 | |
| `~/Library/Containers/com.tencent.QQMusicMac/Data/Library/Application Support/QQMusicMac/iLog/*` | `qq_music.cache` | 1 | |
| `~/Library/Containers/com.tencent.QQMusicMac/Data/Library/Application Support/QQMusicMac/iCache/*` | `qq_music.temp_files` | 2 | Tier 2, because nobody has checked it for unfinished downloads |
| `~/Library/Containers/com.tencent.QQMusicMac/Data/Library/Application Support/QQMusicMac/iTemp/*` | `qq_music.temp_files` | 2 | |
| `~/Library/Containers/com.tencent.QQMusicMac/Data/Library/Caches/*` | `qq_music.cache` | 1 | |
| `~/Library/Caches/com.kugou.mac/*` | `kugou.cache` | 1 | |
| `~/Library/Caches/com.kuwo.mac/*` | `kuwo.cache` | 1 | |
| `~/Library/Caches/com.colliderli.iina` | `iina.cache` | 1 | |
| `~/Library/Caches/org.videolan.vlc` | `vlc.cache` | 1 | |
| `~/Library/Caches/io.mpv` | `mpv.cache` | 1 | |
| `~/Library/Caches/com.iqiyi.player` | `iqiyi.cache` | 1 | |
| `~/Library/Caches/com.tencent.tenvideo` | `tencent_video.cache` | 1 | |
| `~/Library/Containers/com.tencent.tenvideo/Data/Library/Application Support/Upgrade/*` | `tencent_video.cache` | 1 | |
| `~/Library/Containers/com.tencent.tenvideo/Data/Library/Application Support/VideoNative/*` | `tencent_video.cache` | 1 | |
| `~/Library/Containers/com.tencent.tenvideo/Data/Library/Application Support/documentCache/*` | `tencent_video.cache` | 1 | |
| `~/Library/Caches/tv.danmaku.bili/*` | `bilibili.cache` | 1 | |
| `~/Library/Caches/com.douyu.*/*` | `douyu.cache` | 1 | |
| `~/Library/Caches/com.huya.*/*` | `huya.cache` | 1 | |
| `~/Library/Containers/com.wuziqi.SenPlayer/Data/tmp/videoCache/*` | `senplayer.video_cache` | 2 | |
| `~/Library/Caches/smart.stremio*/*` | `stremio.cache` | 1 | |
| `~/Library/Application Support/stremio/stremio-server/stremio-cache/*` | `stremio.cache` | 1 | |
| `~/Library/Caches/net.xmac.aria2gui` | `aria2gui.cache` | 1 | |
| `~/Library/Caches/org.m0k.transmission` | `transmission.cache` | 1 | |
| `~/Library/Caches/com.qbittorrent.qBittorrent` | `qbittorrent.cache` | 1 | |
| `~/Library/Caches/com.downie.Downie-*` | `downie.cache` | 1 | |
| `~/Library/Caches/com.folx.*/*` | `folx.cache` | 1 | |
| `~/Library/Caches/com.charlessoft.pacifist/*` | `pacifist.cache` | 1 | |
| `~/Library/Application Support/com.NeatDownloadManager/<number>` | `neat_download_manager.old_parts` | 2 | By the newest file in the folder, 30 days. Mole looks at `seg.x0`. Never `NeatDB.db` |
| `~/Library/Caches/com.valvesoftware.steam/*` | `steam.cache` | 1 | |
| `~/Library/Application Support/Steam/htmlcache/*` | `steam.cache` | 1 | Only the caches in it. The rest is cookies and the like |
| `~/Library/Application Support/Steam/appcache/*` | `steam.cache` | 1 | Without `stats`, which can have achievements that are not online yet |
| `~/Library/Application Support/Steam/depotcache/*` | `steam.cache` | 1 | |
| `~/Library/Application Support/Steam/steamapps/shadercache/*` | `steam.cache` | 1 | |
| `~/Library/Application Support/Steam/logs/*` | `steam.cache` | 1 | |
| `~/Library/Caches/com.epicgames.EpicGamesLauncher/*` | `epic_games.cache` | 1 | Of `webcache*` only the caches. The rest is cookies and the like |
| `~/Library/Caches/com.blizzard.Battle.net/*` | `battle_net.cache` | 1 | |
| `~/Library/Application Support/Battle.net/Cache/*` | `battle_net.cache` | 1 | |
| `~/Library/Caches/com.ea.*/*` | `ea.cache` | 1 | |
| `~/Library/Caches/com.gog.galaxy/*` | `gog_galaxy.cache` | 1 | |
| `~/Library/Caches/com.riotgames.*/*` | `riot_games.cache` | 1 | |
| `~/Library/Application Support/minecraft/logs/*` | `minecraft.cache` | 1 | |
| `~/Library/Application Support/minecraft/crash-reports/*` | `minecraft.cache` | 1 | After 30 days |
| `~/Library/Application Support/minecraft/webcache/*` | `minecraft.cache` | 1 | Only the caches in it. The rest is cookies and the like |
| `~/Library/Application Support/minecraft/webcache2/*` | `minecraft.cache` | 1 | Only the caches in it. The rest is cookies and the like |
| `~/.lunarclient/game-cache/*` | `lunar_client.cache` | 1 | |
| `~/.lunarclient/launcher-cache/*` | `lunar_client.cache` | 1 | |
| `~/.lunarclient/logs/*` | `lunar_client.cache` | 1 | |
| `~/.lunarclient/offline/*/logs/*` | `lunar_client.cache` | 1 | |
| `~/.lunarclient/offline/files/*/logs/*` | `lunar_client.cache` | 1 | |
| `~/Library/Caches/net.pcsx2.PCSX2/*` | `pcsx2.cache` | 1 | |
| `~/Library/Application Support/PCSX2/cache/*` | `pcsx2.cache` | 1 | |
| `~/Library/Logs/PCSX2/*` | `pcsx2.cache` | 1 | |
| `~/Library/Caches/net.rpcs3.rpcs3/*` | `rpcs3.cache` | 1 | |
| `~/Library/Application Support/rpcs3/logs/*` | `rpcs3.cache` | 1 | |
| `~/Library/Caches/com.youdao.YoudaoDict` | `youdao_dict.cache` | 1 | |
| `~/Library/Caches/com.eudic.*` | `eudic.cache` | 1 | |
| `~/Library/Caches/com.bob-build.Bob` | `bob.cache` | 1 | |
| `~/Library/Caches/com.cleanshot.*` | `cleanshot.cache` | 2 | Tier 2, because nobody has checked it for captures that are not saved yet |
| `~/Library/Caches/com.reincubate.camo` | `camo.cache` | 1 | |
| `~/Library/Caches/com.xnipapp.xnip` | `xnip.cache` | 1 | |
| `~/Library/Caches/com.readdle.smartemail-Mac` | `spark_mail.cache` | 2 | Tier 2, as for the other mail apps |
| `~/Library/Caches/com.airmail.*` | `airmail.cache` | 2 | Tier 2, as for the other mail apps |
| `~/Library/Caches/com.todoist.mac.Todoist` | `todoist.cache` | 1 | |
| `~/Library/Caches/com.any.do.*` | `any_do.cache` | 1 | |
| `~/.zcompdump*` | `zsh.completion_cache` | 1 | A few kB |
| `~/.lesshst` | `privacy.less_history` | 3 | What the user searched for in `less`. Shown, never cleaned. `undust privacy` does not list it yet |
| `~/.viminfo.tmp` | `vim.crash_leftovers` | 2 | Left when Vim crashed, a few kB |
| `~/.wget-hsts` | `privacy.wget_hosts` | 3 | Which sites need encryption, and with it which were visited. Shown, never cleaned. `undust privacy` does not list it yet |
| `~/.cacher/logs/*` | `cacher.logs` | 1 | |
| `~/.kite/logs/*` | `kite.logs` | 1 | |
| `~/Library/Caches/dev.warp.Warp-Stable/*` | `warp.cache` | 1 | |
| `~/Library/Logs/warp.log` | `warp.cache` | 1 | Warp's program is called `stable` |
| `~/Library/Caches/SentryCrash/Warp/*` | `warp.cache` | 1 | |
| `~/Library/Caches/com.mitchellh.ghostty/*` | `ghostty.cache` | 1 | |
| `~/Library/Caches/com.runjuu.Input-Source-Pro/*` | `input_source_pro.cache` | 1 | |
| `~/Library/Caches/macos-wakatime.WakaTime/*` | `wakatime.cache` | 1 | |
| `~/Library/Application Support/WeType/com.onevcat.Kingfisher.ImageCache.WeType/*` | `wetype.cache` | 1 | |
| `~/Library/Application Support/WeType/DictUpdate/*` | `wetype.cache` | 1 | |
| `~/Library/Application Support/mihomo-party/Cache/*` | `mihomo_party.cache` | 1 | |
| `~/Library/Application Support/mihomo-party/Code Cache/*` | `mihomo_party.cache` | 1 | |
| `~/Library/Application Support/mihomo-party/GPUCache/*` | `mihomo_party.cache` | 1 | |
| `~/Library/Application Support/mihomo-party/DawnGraphiteCache/*` | `mihomo_party.cache` | 1 | |
| `~/Library/Application Support/mihomo-party/DawnWebGPUCache/*` | `mihomo_party.cache` | 1 | |
| `~/Library/Application Support/mihomo-party/logs/*` | `mihomo_party.cache` | 1 | |
| `~/Library/Caches/ws.stash.app.mac/*` | `stash.cache` | 1 | |
| `~/Library/Caches/notion.id/*` | `user.app_caches` | 1 | |
| `~/Library/Caches/md.obsidian/*` | `obsidian.cache` | 1 | |
| `~/Library/Caches/com.logseq.*/*` | `logseq.cache` | 1 | |
| `~/Library/Caches/com.bear-writer.*/*` | `bear.cache` | 1 | |
| `~/Library/Caches/com.evernote.*/*` | `evernote.cache` | 1 | |
| `~/Library/Caches/com.yinxiang.*/*` | `yinxiang.cache` | 1 | |
| `~/Library/Caches/com.runningwithcrayons.Alfred/*` | `alfred.cache` | 1 | |
| `~/Library/Caches/cx.c3.theunarchiver/*` | `the_unarchiver.cache` | 1 | |
| `~/Library/Caches/com.teamviewer.*/*` | `teamviewer.cache` | 1 | |
| `~/Library/Caches/com.anydesk.*/*` | `anydesk.cache` | 1 | |
| `~/Library/Caches/com.todesk.*/*` | `todesk.cache` | 1 | |
| `~/Library/Caches/com.sunlogin.*/*` | `sunlogin.cache` | 1 | |
| `~/Library/Caches/com.dropbox.*` | `dropbox.cache` | 2 | May hold files that are not uploaded yet, so tier 2 |
| `~/Library/Caches/com.getdropbox.dropbox` | `dropbox.cache` | 2 | May hold files that are not uploaded yet, so tier 2 |
| `~/Library/Caches/com.google.GoogleDrive` | `google_drive.cache` | 2 | May hold files that are not uploaded yet, so tier 2 |
| `~/Library/Caches/com.baidu.netdisk` | `baidu_netdisk.cache` | 2 | May hold files that are not uploaded yet, so tier 2 |
| `~/Library/Caches/com.alibaba.teambitiondisk` | `aliyun_drive.cache` | 2 | May hold files that are not uploaded yet, so tier 2 |
| `~/Library/Caches/com.box.desktop` | `box.cache` | 2 | May hold files that are not uploaded yet, so tier 2 |
| `~/Library/Caches/com.microsoft.OneDrive` | `onedrive.cache` | 2 | May hold files that are not uploaded yet, so tier 2 |
| `~/Library/Caches/com.microsoft.Word` | `word.cache` | 1 | |
| `~/Library/Containers/com.microsoft.Word/Data/Library/Caches/*` | `word.cache` | 1 | |
| `~/Library/Containers/com.microsoft.Word/Data/tmp/*` | `word.temp_files` | 2 | Never documents. `documents.recovery` keeps the automatically saved ones |
| `~/Library/Containers/com.microsoft.Word/Data/Library/Logs/*` | `word.cache` | 1 | |
| `~/Library/Caches/com.microsoft.Excel` | `excel.cache` | 1 | |
| `~/Library/Containers/com.microsoft.Excel/Data/Library/Caches/*` | `excel.cache` | 1 | |
| `~/Library/Containers/com.microsoft.Excel/Data/tmp/*` | `excel.temp_files` | 2 | Never documents. `documents.recovery` keeps the automatically saved ones |
| `~/Library/Containers/com.microsoft.Excel/Data/Library/Logs/*` | `excel.cache` | 1 | |
| `~/Library/Caches/com.microsoft.Powerpoint` | `powerpoint.cache` | 1 | |
| `~/Library/Caches/com.microsoft.Outlook/*` | `outlook.cache` | 2 | |
| `~/Library/Caches/com.apple.iWork.*` | `iwork.cache` | 1 | |
| `~/Library/Caches/com.kingsoft.wpsoffice.mac` | `wps_office.cache` | 1 | |
| `~/Library/Caches/org.mozilla.thunderbird/*` | `thunderbird.cache` | 1 | |
| `~/Library/Caches/com.apple.mail/*` | `apple_mail.cache` | 2 | |
| `~/Library/Caches/com.utmapp.UTM/*` | `utm.cache` | 1 | |
| `~/Library/Containers/com.utmapp.UTM/Data/Library/Caches/*` | `utm.cache` | 1 | |
| `~/Library/Containers/com.utmapp.UTM/Data/tmp/*` | `utm.temp_files` | 2 | Never disks. `virtual_machines.disks` keeps the machines |
| `~/Library/Caches/com.vmware.fusion` | `vmware_fusion.cache` | 1 | |
| `~/Library/Caches/com.parallels.*` | `parallels.cache` | 1 | |
| `~/VirtualBox VMs/.cache` | `virtualbox.cache` | 2 | Next to virtual machines, which `virtual_machines.disks` keeps |
| `~/Library/Caches/lima/download/by-url-sha256/*` | `lima.download_cache` | 1 | |
| `~/.vagrant.d/tmp/*` | `vagrant.temp_files` | 1 | |

## Developer

From `dev.sh`, `brew.sh`, `maven.sh`, and the Xcode and editor parts of `app_caches.sh`. Where a tool has a cleanup command, one of the two rows is enough: the command, or the folder to the Trash. Rules use the usual place of a cache. One that was moved with a variable such as `$COREPACK_HOME` is missed, not guessed.

| Mole target | Undust | Tier | Note |
|---|---|---|---|
| `~/Library/Developer/Xcode/DerivedData/*` | `xcode.derived_data` | 1 | |
| `~/Library/Developer/CoreSimulator/Caches/*` | `simulator.caches` | 1 | |
| `~/Library/Developer/CoreSimulator/Devices/*/data/tmp/*` | `simulator.app_caches` | 2 | |
| `~/Library/Logs/CoreSimulator/*` | `simulator.logs` | 1 | |
| `~/Library/Caches/com.apple.dt.Xcode/*` | `xcode.cache` | 1 | |
| `~/Library/Developer/Xcode/iOS Device Logs/*` | `xcode.device_logs` | 2 | Only what is 30 days old |
| `~/Library/Developer/Xcode/watchOS Device Logs/*` | `xcode.device_logs` | 2 | Only what is 30 days old |
| `~/Library/Developer/Xcode/Products/*` | `xcode.products` | 2 | Without archives and debug symbols |
| `~/Library/Developer/Xcode/DocumentationCache/*` | `xcode.cache` | 1 | |
| `~/Library/Developer/Xcode/DocumentationIndex/*` | `xcode.cache` | 1 | |
| `xcrun simctl delete unavailable` | `xcode.unavailable_simulators` | 2 | The same command |
| `~/.vscode/extensions/<named in .obsolete>` | partly `editors.extensions` | 3 | Shows all of them. Needs the engine: which ones are old is in the file `.obsolete`. The editor deletes those itself at its next start |
| `~/.vscode-insiders/extensions/<named in .obsolete>` | partly `editors.extensions` | 3 | Shows all of them. Needs the engine: which ones are old is in the file `.obsolete`. The editor deletes those itself at its next start |
| `~/.cursor/extensions/<named in .obsolete>` | partly `editors.extensions` | 3 | Shows all of them. Needs the engine: which ones are old is in the file `.obsolete`. The editor deletes those itself at its next start |
| `~/Library/Application Support/Code/logs/*` | `vscode.cache` | 1 | |
| `~/Library/Application Support/Code/Cache/*` | `vscode.cache` | 1 | |
| `~/Library/Application Support/Code/CachedExtensions/*` | `vscode.cache` | 1 | |
| `~/Library/Application Support/Code/CachedData/*` | `vscode.cache` | 1 | |
| `~/Library/Application Support/Code/WebStorage/*/CacheStorage/*` | `vscode.web_storage` | 2 | Offline data of web views, not only a cache |
| `~/Library/Caches/com.sublimetext.*/*` | `sublime_text.cache` | 1 | |
| `~/Library/Caches/Zed/*` | `zed.cache` | 1 | |
| `~/Library/Logs/Zed/*` | `zed.cache` | 1 | |
| `~/Library/Application Support/CodeBuddyExtension/Cache/*` | `codebuddy.cache` | 1 | |
| `~/Library/Application Support/CodeBuddyExtension/logs/*` | `codebuddy.cache` | 1 | |
| `~/Library/Application Support/CodeBuddy CN/Cache/*` | `codebuddy.cache` | 1 | |
| `~/Library/Application Support/CodeBuddy CN/CachedData/*` | `codebuddy.cache` | 1 | |
| `~/Library/Application Support/CodeBuddy CN/CachedExtensionVSIXs/*` | `codebuddy.cache` | 1 | |
| `~/Library/Application Support/CodeBuddy CN/Code Cache/*` | `codebuddy.cache` | 1 | |
| `~/Library/Application Support/CodeBuddy CN/GPUCache/*` | `codebuddy.cache` | 1 | |
| `~/Library/Application Support/CodeBuddy CN/DawnGraphiteCache/*` | `codebuddy.cache` | 1 | |
| `~/Library/Application Support/CodeBuddy CN/DawnWebGPUCache/*` | `codebuddy.cache` | 1 | |
| `~/Library/Application Support/CodeBuddy CN/logs/*` | `codebuddy.cache` | 1 | |
| `corepack cache clean` | `corepack.cache` | 1 | The same files, to the Trash |
| `~/.cache/node/corepack/*` | `corepack.cache` | 1 | In its usual place |
| `uv cache prune` | `uv.cache` | 1 | The same command |
| `~/.cache/uv/*` | `uv.cache` | 1 | `uv cache prune` decides what can go |
| `conda clean --yes --index-cache --tarballs --logfiles` | `conda.downloads` | 1 | The same files, to the Trash |
| `~/.conda/pkgs` | `conda.packages` | 2 | Shown only. Environments link to them |
| `~/anaconda3/pkgs` | `conda.packages` | 2 | Shown only. Environments link to them |
| `~/miniconda3/pkgs` | `conda.packages` | 2 | Shown only. Environments link to them |
| `~/miniforge3/pkgs` | `conda.packages` | 2 | Shown only. Environments link to them |
| `~/mambaforge/pkgs` | `conda.packages` | 2 | Shown only. Environments link to them |
| `npm cache clean --force` | `npm.cache` | 1 | The same command |
| `pnpm store prune` | `pnpm.store` | 2 | The same command |
| `~/.bun/install/cache/*` | `bun.cache` | 1 | In its usual place |
| `~/.tnpm/_cacache/*` | `tnpm.cache` | 1 | |
| `~/.tnpm/_logs/*` | `tnpm.cache` | 1 | |
| `~/.yarn/cache/*` | `yarn.berry_cache` | 2 | Together with `~/.yarn/berry/cache`. Projects can run packages straight from there, so tier 2 |
| `~/Library/Caches/Yarn/*` | `yarn.cache` | 1 | To the Trash |
| `bun pm cache rm` | `bun.cache` | 1 | The same files, to the Trash |
| `~/.npm/_cacache/*` | `npm.cache` | 1 | `npm cache clean` empties it |
| `~/.npm/_npx/*` | `npm.npx` | 2 | Programs run from here. Not while node runs |
| `~/.npm/_logs/*` | `npm.logs` | 1 | |
| `~/.npm/_prebuilds/*` | `npm.logs` | 1 | |
| `pip3 cache purge` | `pip.cache` | 1 | The same command |
| `~/.pyenv/cache/*` | `pyenv.cache` | 1 | |
| `~/.cache/poetry/*` | `poetry.cache` | 1 | Together with `~/Library/Caches/pypoetry`. Never the virtual environments |
| `~/.cache/ruff/*` | `python.tool_caches` | 1 | |
| `~/.cache/mypy/*` | `python.tool_caches` | 1 | |
| `~/.pytest_cache/*` | `python.tool_caches` | 1 | |
| `~/.jupyter/runtime/*` | `jupyter.runtime` | 2 | Together with `~/Library/Jupyter/runtime` |
| `~/.cache/huggingface/*` | `huggingface.hub`, `huggingface.datasets` | 3 | Without `token` and `stored_tokens`. Mole skips the folder by default |
| `~/.cache/torch/*` | `pytorch.hub` | 3 | Has downloaded models, so tier 3 |
| `~/.cache/tensorflow/*` | `tensorflow.downloads` | 2 | |
| `~/.cache/wandb/*` | `wandb.cache` | 2 | |
| `go clean -modcache` | `go.module_cache` | 2 | The same command |
| `go clean -cache` | `go.build_cache` | 1 | The same command |
| `mise cache clear` | `mise.cache` | 1 | The same files, to the Trash |
| `~/Library/Caches/mise/*` | `mise.cache` | 1 | In its usual place |
| `~/.cargo/registry/cache/*` | `cargo.registry` | 1 | |
| `~/.cargo/git/*` | `cargo.registry` | 1 | |
| `~/.rustup/downloads/*` | `rustup.downloads` | 1 | |
| `~/.rbenv/cache/*` | `ruby.downloads` | 1 | |
| `~/.gem/specs/*` | `ruby.downloads` | 1 | |
| `~/.gem/ruby/*/cache/*.gem` | `ruby.downloads` | 1 | |
| `~/.bundle/cache/*` | `ruby.downloads` | 1 | |
| `~/.cpan/build/*` | `cpan.cache` | 1 | |
| `~/.cpan/sources/*` | `cpan.cache` | 1 | |
| `~/.rustup/toolchains/*` | `rustup.toolchains` | 3 | Shown only, like in Mole. Projects may need a certain one |
| `~/.docker/buildx/cache/*` | `docker.buildx_cache` | 1 | |
| `docker system prune --filter until=720h` | `docker.build_cache`, `undust report` | 2 | `undust report` lists images, containers and volumes from `docker system df`, volumes as tier 3. Undust never runs `system prune`: it removes stopped containers |
| `~/Library/Group Containers/*dev.orbstack/data` | `containers.vm_disks` | 4 | Images, containers and volumes |
| `nix-collect-garbage --delete-older-than 30d` | partly `nix.store` | 2 | Shown only, with the command. Needs the engine: only Nix can tell how much it would free |
| `~/.kube/cache/*` | `undust kept` | 4 | Only the size: the path guard refuses `~/.kube`, where the sign-ins to clusters are |
| `~/.local/share/containers/storage/tmp/*` | `podman.temporary` | 2 | |
| `~/.aws/cli/cache/*` | `undust kept` | 4 | Only the size: the path guard refuses `~/.aws`. Temporary sign-ins of roles, next to the keys |
| `~/.config/gcloud/logs/*` | `undust kept` | 4 | Only the size: the path guard refuses `~/.config/gcloud`, where the sign-ins are |
| `~/.azure/logs/*` | `azure.logs` | 1 | |
| `~/.cache/typescript/*` | `typescript.cache` | 1 | |
| `~/.cache/electron/*` | `electron.downloads` | 1 | |
| `~/.cache/node-gyp/*` | `node_gyp.headers` | 1 | |
| `~/.node-gyp/*` | `node_gyp.headers` | 1 | |
| `~/.turbo/cache/*` | `javascript.build_caches` | 1 | |
| `~/.vite/cache/*` | `javascript.build_caches` | 1 | |
| `~/.cache/vite/*` | `javascript.build_caches` | 1 | |
| `~/.cache/webpack/*` | `javascript.build_caches` | 1 | |
| `~/.parcel-cache/*` | `javascript.build_caches` | 1 | |
| `~/.cache/eslint/*` | `javascript.build_caches` | 1 | |
| `~/.cache/prettier/*` | `javascript.build_caches` | 1 | |
| `~/Library/Android/sdk/ndk/*` | `android.sdk` | 2 | Shown only, like in Mole. Projects ask for exact versions |
| `/Library/Developer/Xcode/DocumentationCache/DeveloperDocumentation*.index` | `xcode.system_documentation` | 2 | Shown only: belongs to root |
| `~/Library/Developer/XCTestDevices` | `xcode.test_devices` | 2 | |
| `/Library/Developer/CoreSimulator/Caches/*` | `simulator.system_caches` | 2 | Shown only: belongs to root. Often several GB |
| `~/Library/Developer/Xcode/iOS DeviceSupport/*/Symbols/System/Library/Caches/*` | `xcode.device_support` | 2 | Not a cache: most of the symbols of that version are here. Goes with the version |
| `~/Library/Developer/Xcode/iOS DeviceSupport/*.log` | `xcode.device_support_logs` | 1 | |
| `~/Library/Developer/Xcode/watchOS DeviceSupport/*/Symbols/System/Library/Caches/*` | `xcode.device_support` | 2 | Not a cache: most of the symbols of that version are here. Goes with the version |
| `~/Library/Developer/Xcode/watchOS DeviceSupport/*.log` | `xcode.device_support_logs` | 1 | |
| `~/Library/Developer/Xcode/tvOS DeviceSupport/*/Symbols/System/Library/Caches/*` | `xcode.device_support` | 2 | Not a cache: most of the symbols of that version are here. Goes with the version |
| `~/Library/Developer/Xcode/tvOS DeviceSupport/*.log` | `xcode.device_support_logs` | 1 | |
| `/Library/Developer/CoreSimulator/Volumes/*` | `simulator.runtimes` | 2 | Shown only, with the command. One that is in use is another disk, so it is listed without a size |
| `/Library/Developer/CoreSimulator/Cryptex/*` | `simulator.runtimes` | 2 | Shown only, with the command. One that is in use is another disk, so it is listed without a size |
| `~/Library/Developer/CoreSimulator/Profiles/Runtimes/*/Contents/Resources/RuntimeRoot/System/Library/Caches/*` | `simulator.runtimes` | 2 | Shown as part of the runtime it is in |
| `~/Library/Caches/Google/AndroidStudio*/*` | `android_studio.cache` | 1 | Only the search indexes. Local History is next to them |
| `~/.android/build-cache/*` | `android.caches` | 1 | |
| `~/.android/cache/*` | `android.caches` | 1 | |
| `~/Library/Developer/Xcode/UserData/IB Support/*` | `xcode.cache` | 1 | |
| `~/.cache/swift-package-manager/*` | `swiftpm.cache` | 1 | |
| `~/Library/Caches/org.swift.swiftpm/*` | `swiftpm.cache` | 1 | |
| `~/.expo/expo-go/*` | `expo.caches` | 1 | |
| `~/.expo/android-apk-cache/*` | `expo.caches` | 1 | |
| `~/.expo/ios-simulator-app-cache/*` | `expo.caches` | 1 | |
| `~/.expo/native-modules-cache/*` | `expo.caches` | 1 | |
| `~/.expo/schema-cache/*` | `expo.caches` | 1 | |
| `~/.expo/template-cache/*` | `expo.caches` | 1 | |
| `~/.expo/versions-cache/*` | `expo.caches` | 1 | |
| `~/Library/Developer/Xcode/iOS DeviceSupport/*` | `xcode.device_support` | 2 | Versions that did not change for 90 days. Mole keeps the newest two instead, which needs the engine |
| `~/Library/Developer/Xcode/watchOS DeviceSupport/*` | `xcode.device_support` | 2 | Versions that did not change for 90 days. Mole keeps the newest two instead, which needs the engine |
| `~/Library/Developer/Xcode/tvOS DeviceSupport/*` | `xcode.device_support` | 2 | Versions that did not change for 90 days. Mole keeps the newest two instead, which needs the engine |
| `~/.sbt/boot/*` | `scala.downloads` | 1 | |
| `~/.sbt/launchers/*` | `scala.downloads` | 1 | |
| `~/.ivy2/cache/*` | `scala.downloads` | 1 | |
| `~/.gradle/caches/build-cache-*/*` | `gradle.caches` | 2 | Undust offers all of `~/.gradle/caches` |
| `~/.gradle/notifications/*` | `gradle.temporary` | 1 | |
| `~/.gradle/daemon/*` | `gradle.daemon_logs` | 1 | |
| `~/.gradle/workers/*` | `gradle.temporary` | 1 | |
| `~/Library/Application Support/JetBrains/Toolbox/apps/*/ch-*/<version>` | partly `jetbrains.toolbox_versions` | 2 | Shown only, without the newest of each channel (`keep_newest`). Toolbox keeps the way back itself |
| `~/Library/Logs/JetBrains/*` | `jetbrains.logs`, `user.old_logs` | 1 | Logs of each IDE version. Others, such as Toolbox, after 30 days |
| `~/Library/Application Support/Claude/claude-code/<version>` | partly `claude_code.versions` | 2 | Only shown. The newest of the folder and the one a link in `~/.local/bin` leads to are kept (`keep_newest`): `undust report` lists them as tier 4, the older ones as tier 2 |
| `~/Library/Application Support/Claude/claude-code-vm/<version>` | partly `claude_code.versions` | 2 | Only shown. The newest of the folder and the one a link in `~/.local/bin` leads to are kept (`keep_newest`): `undust report` lists them as tier 4, the older ones as tier 2 |
| `~/.local/share/claude/versions/<version>` | partly `claude_code.versions` | 2 | Only shown. The newest of the folder and the one a link in `~/.local/bin` leads to are kept (`keep_newest`): `undust report` lists them as tier 4, the older ones as tier 2 |
| `~/.local/share/cursor-agent/versions/<version>` | partly `cursor_agent.versions` | 2 | Only shown. The newest of the folder and the one a link in `~/.local/bin` leads to are kept (`keep_newest`): `undust report` lists them as tier 4, the older ones as tier 2 |
| `~/.copilot/pkg/universal/<version>` | partly `copilot.versions` | 2 | Only shown. The newest of the folder and the one a link in `~/.local/bin` leads to are kept (`keep_newest`): `undust report` lists them as tier 4, the older ones as tier 2 |
| `~/.composer/cache/*` | `composer.cache` | 1 | |
| `~/Library/Caches/composer/*` | `composer.cache` | 1 | |
| `~/.nuget/packages/*` | `nuget.packages` | 2 | Projects build from here, so they need a restore afterwards |
| `~/.cache/bazel/*` | `bazel.output` | 2 | Together with `/private/var/tmp/_bazel_<user>`. Shown only: its files are read-only, so the Trash cannot be emptied |
| `~/.cache/zig/*` | `zig.cache` | 1 | |
| `~/Library/Caches/deno/*` | `deno.cache` | 1 | Without `location_data`, where programs save things |
| `~/.cache/terraform/*` | `terraform.cache` | 1 | |
| `~/.grafana/cache/*` | `grafana.cache` | 1 | |
| `~/.prometheus/data/wal/*` | `prometheus.data` | 4 | Not a cache: the newest measurements, before Prometheus writes them to its database |
| `~/.jenkins/workspace/*/target/*` | `jenkins.build_output` | 2 | |
| `~/.cache/gitlab-runner/*` | `ci_tools.caches` | 1 | |
| `~/.github/cache/*` | `ci_tools.caches` | 1 | |
| `~/.circleci/cache/*` | `ci_tools.caches` | 1 | |
| `~/.sonar/*` | `ci_tools.caches` | 1 | Only `~/.sonar/cache`. Settings can be next to it |
| `~/Library/Caches/com.sequel-ace.sequel-ace/*` | `database_apps.cache` | 1 | |
| `~/Library/Caches/com.eggerapps.Sequel-Pro/*` | `database_apps.cache` | 1 | |
| `~/Library/Caches/redis-desktop-manager/*` | `database_apps.cache` | 1 | |
| `~/Library/Caches/com.navicat.*` | `database_apps.cache` | 1 | |
| `~/Library/Caches/com.dbeaver.*` | `database_apps.cache` | 1 | |
| `~/Library/Caches/com.redis.RedisInsight` | `database_apps.cache` | 1 | |
| `~/Library/Caches/com.postmanlabs.mac/*` | `user.app_caches` | 1 | |
| `~/Library/Caches/com.konghq.insomnia/*` | `api_apps.cache` | 1 | |
| `~/Library/Caches/com.tinyapp.TablePlus/*` | `database_apps.cache` | 1 | |
| `~/Library/Caches/com.getpaw.Paw/*` | `api_apps.cache` | 1 | |
| `~/Library/Caches/com.charlesproxy.charles/*` | `api_apps.cache` | 1 | |
| `~/Library/Caches/com.proxyman.NSProxy/*` | `api_apps.cache` | 1 | |
| `~/.cache/codex-runtimes/*` | `codex.incomplete_runtimes` | 2 | By name. One that only lacks its `runtime.json` stays, like the complete ones (`agents.plugins`) |
| `~/.codex` | `codex.sessions` | 3 | Mole only shows it. `codex.logs` cleans the logs. Sign-in, databases and plugins are tier 4 (`agents.*`) |
| `~/.gemini/antigravity-browser-profile/Default/Cache/*` | `antigravity.cache` | 1 | |
| `~/.gemini/antigravity-browser-profile/Default/Code Cache/*` | `antigravity.cache` | 1 | |
| `~/.gemini/antigravity-browser-profile/Default/GPUCache/*` | `antigravity.cache` | 1 | |
| `~/.gemini/antigravity-browser-profile/Default/DawnGraphiteCache/*` | `antigravity.cache` | 1 | |
| `~/.gemini/antigravity-browser-profile/Default/DawnWebGPUCache/*` | `antigravity.cache` | 1 | |
| `~/.gemini/antigravity-browser-profile/GraphiteDawnCache/*` | `antigravity.cache` | 1 | |
| `~/.gemini/antigravity-browser-profile/component_crx_cache/*` | `antigravity.cache` | 1 | |
| `~/.gemini/antigravity-browser-profile/extensions_crx_cache/*` | `antigravity.cache` | 1 | |
| `~/.gemini/tmp/*` | `gemini.chats` | 3 | Not only temporary files: Gemini CLI keeps chats and restore points here |
| `~/.gemini/antigravity-browser-profile/Default/Service Worker/CacheStorage/*` | `antigravity.chats` | 3 | Some websites keep work in it |
| `~/.cache/chrome-devtools-mcp/chrome-profile/Default/Cache/*` | `chrome_devtools_mcp.cache` | 1 | |
| `~/.cache/chrome-devtools-mcp/chrome-profile/Default/Code Cache/*` | `chrome_devtools_mcp.cache` | 1 | |
| `~/.cache/chrome-devtools-mcp/chrome-profile/Default/GPUCache/*` | `chrome_devtools_mcp.cache` | 1 | |
| `~/.cache/chrome-devtools-mcp/chrome-profile/Default/DawnGraphiteCache/*` | `chrome_devtools_mcp.cache` | 1 | |
| `~/.cache/chrome-devtools-mcp/chrome-profile/Default/DawnWebGPUCache/*` | `chrome_devtools_mcp.cache` | 1 | |
| `~/.cache/chrome-devtools-mcp/chrome-profile/Default/DawnCache/*` | `chrome_devtools_mcp.cache` | 1 | |
| `~/.cache/chrome-devtools-mcp/chrome-profile/Default/GrShaderCache/*` | `chrome_devtools_mcp.cache` | 1 | |
| `~/.cache/chrome-devtools-mcp/chrome-profile/Default/GraphiteDawnCache/*` | `chrome_devtools_mcp.cache` | 1 | |
| `~/.cache/chrome-devtools-mcp/chrome-profile/GraphiteDawnCache/*` | `chrome_devtools_mcp.cache` | 1 | |
| `~/.cache/chrome-devtools-mcp/chrome-profile/component_crx_cache/*` | `chrome_devtools_mcp.cache` | 1 | |
| `~/.cache/chrome-devtools-mcp/chrome-profile/extensions_crx_cache/*` | `chrome_devtools_mcp.cache` | 1 | |
| `~/.cache/chrome-devtools-mcp/chrome-profile/Default/Service Worker/CacheStorage/*` | `chrome_devtools_mcp.offline_data` | 3 | Some websites keep work in it |
| `<project>/.claude/worktrees/*` | partly `undust purge` | 3 | Build artifacts in them. Missing: the work trees themselves, which may hold work that is nowhere else. Needs the engine: `git status` and unpushed commits. A rule would keep `undust purge` out |
| `~/Library/Caches/com.unity3d.*/*` | `unity.cache` | 1 | |
| `~/Library/Caches/com.mongodb.compass/*` | `database_apps.cache` | 1 | |
| `~/Library/Caches/com.github.GitHubDesktop/*` | `github_desktop.cache` | 1 | |
| `~/Library/Caches/SentryCrash/*` | `crash_reporters.cache` | 1 | |
| `~/Library/Caches/KSCrash/*` | `crash_reporters.cache` | 1 | |
| `~/Library/Caches/com.crashlytics.data/*` | `crash_reporters.cache` | 1 | |
| `~/Library/Application Support/Antigravity/Cache/*` | `antigravity.cache` | 1 | |
| `~/Library/Application Support/Antigravity/Code Cache/*` | `antigravity.cache` | 1 | |
| `~/Library/Application Support/Antigravity/GPUCache/*` | `antigravity.cache` | 1 | |
| `~/Library/Application Support/Antigravity/DawnGraphiteCache/*` | `antigravity.cache` | 1 | |
| `~/Library/Application Support/Antigravity/DawnWebGPUCache/*` | `antigravity.cache` | 1 | |
| `~/Library/Application Support/Filo/production/Cache/*` | `filo.web_cache` | 1 | |
| `~/Library/Application Support/Filo/production/Code Cache/*` | `filo.web_cache` | 1 | |
| `~/Library/Application Support/Filo/production/GPUCache/*` | `filo.web_cache` | 1 | |
| `~/Library/Application Support/Filo/production/DawnGraphiteCache/*` | `filo.web_cache` | 1 | |
| `~/Library/Application Support/Filo/production/DawnWebGPUCache/*` | `filo.web_cache` | 1 | |
| `~/Library/Application Support/Claude/Cache/*` | `claude_desktop.web_cache` | 1 | |
| `~/Library/Application Support/Claude/Code Cache/*` | `claude_desktop.web_cache` | 1 | |
| `~/Library/Application Support/Claude/GPUCache/*` | `claude_desktop.web_cache` | 1 | |
| `~/Library/Application Support/Claude/DawnGraphiteCache/*` | `claude_desktop.web_cache` | 1 | |
| `~/Library/Application Support/Claude/DawnWebGPUCache/*` | `claude_desktop.web_cache` | 1 | |
| `~/Library/Application Support/Claude/sentry/*` | `claude_desktop.web_cache` | 1 | |
| `~/Library/Application Support/Claude/pending-uploads/*` | `claude_desktop.work` | 3 | Files of the user that are not sent yet |
| `~/Library/Application Support/Qoder/Cache/*` | `qoder.cache` | 1 | |
| `~/Library/Application Support/Qoder/CachedData/*` | `qoder.cache` | 1 | |
| `~/Library/Application Support/Qoder/CachedExtensionVSIXs/*` | `qoder.cache` | 1 | |
| `~/Library/Application Support/Qoder/Code Cache/*` | `qoder.cache` | 1 | |
| `~/Library/Application Support/Qoder/GPUCache/*` | `qoder.cache` | 1 | |
| `~/Library/Application Support/Qoder/DawnGraphiteCache/*` | `qoder.cache` | 1 | |
| `~/Library/Application Support/Qoder/DawnWebGPUCache/*` | `qoder.cache` | 1 | |
| `~/Library/Application Support/Qoder/logs/*` | `qoder.cache` | 1 | |
| `~/.cache/prisma/*` | `prisma.engines` | 1 | |
| `~/.cache/opencode/*` | `opencode.cache` | 1 | |
| `~/.local/share/opencode/snapshot/*` | `opencode.sessions` | 3 | What OpenCode needs to undo its changes |
| `~/.local/share/opencode/log/*` | `opencode.cache` | 1 | |
| `~/Library/Caches/ms-playwright/*` | `system.protected_caches` | 4 | Test tools run these browsers. Mole skips them by default |
| `~/Library/Application Support/com.wondershare.Installer/*` | `wondershare.installer` | 2 | |
| `~/.local/share/cursor-agent/**/*.log` | `cursor_agent.logs` | 1 | After 7 days, like in Mole |
| `~/.gitconfig.lock` | `git.config_leftovers` | 3 | |
| `~/.gitconfig.bak*` | `git.config_leftovers` | 3 | |
| `~/.oh-my-zsh/cache/*` | `oh_my_zsh.cache` | 1 | |
| `~/.config/fish/fish_history.bak*` | `shell.history_backups` | 3 | Shell history |
| `~/.bash_history.bak*` | `shell.history_backups` | 3 | Shell history |
| `~/.zsh_history.bak*` | `shell.history_backups` | 3 | Shell history |
| `~/.cache/pre-commit/*` | `pre_commit.cache` | 1 | Without `patch*`, which are changes that were not committed |
| `~/.cache/curl/*` | `network_tools.cache` | 1 | |
| `~/.cache/wget/*` | `network_tools.cache` | 1 | |
| `~/Library/Caches/curl/*` | `network_tools.cache` | 1 | |
| `~/Library/Caches/wget/*` | `network_tools.cache` | 1 | |
| `~/.hex/cache/*` | `hex.cache` | 1 | |
| `~/.cabal/packages/*` | `cabal.packages` | 1 | |
| `~/.opam/download-cache/*` | `opam.downloads` | 1 | |
| `~/Library/Caches/Homebrew/*` | `homebrew.cache` | 1 | `brew cleanup` empties it |
| `/opt/homebrew/var/homebrew/locks/*` | `homebrew.cache` | 1 | `brew cleanup` removes the locks that no `brew` holds. No rule of its own: empty files, and removing one while `brew` runs breaks it |
| `/usr/local/var/homebrew/locks/*` | `homebrew.cache` | 1 | The same, for Homebrew on Intel |
| `brew cleanup --prune=30` | `homebrew.cache` | 1 | Undust uses `--prune=all` |
| `brew autoremove` | left out | 4 | Not a cleanup: it uninstalls programs. Even `--dry-run` downloads Homebrew's package index and writes caches into the home folder, so no read-only command of Undust may ask it |
| `~/.m2/repository/*` | `maven.repository` | 3 | Shown only: `mvn install` puts your own packages here, and those may be the only copy. Mole skips it by default |

## User

From `user.sh` and `apps.sh`.

| Mole target | Undust | Tier | Note |
|---|---|---|---|
| `~/.Trash/*` | `user.trash` | 3 | Only the size. The user empties it in Finder. `undust kept` has the Trash of other disks |
| `~/Library/Caches/*` | partly `user.app_caches`, `undust scan` | 1 | `undust scan` lists folders of 200 MB or more that no rule knows, with their app. Missing: cleaning apps that have no rule. One rule for all is refused on purpose, because some tools run from there |
| `~/Library/Logs/*` | `user.old_logs`, `user.crash_reports` | 1 | After 30 days, and only what is a log or a report by its name or folder |
| `~/Library/Preferences/com.apple.recentitems.plist` | `privacy.recent_items` | 3 | Only shown. A trace, not space. Also `.sfl3` and `.sfl4` of newer macOS versions |
| `~/Library/Application Support/com.apple.sharedfilelist/com.apple.LSSharedFileList.RecentApplications.sfl2` | `privacy.recent_items` | 3 | Only shown. A trace, not space. Also `.sfl3` and `.sfl4` of newer macOS versions |
| `~/Library/Application Support/com.apple.sharedfilelist/com.apple.LSSharedFileList.RecentDocuments.sfl2` | `privacy.recent_items` | 3 | Only shown. A trace, not space. Also `.sfl3` and `.sfl4` of newer macOS versions |
| `~/Library/Application Support/com.apple.sharedfilelist/com.apple.LSSharedFileList.RecentServers.sfl2` | `privacy.recent_items` | 3 | Only shown. A trace, not space. Also `.sfl3` and `.sfl4` of newer macOS versions |
| `~/Library/Application Support/com.apple.sharedfilelist/com.apple.LSSharedFileList.RecentHosts.sfl2` | `privacy.recent_items` | 3 | Only shown. A trace, not space. Also `.sfl3` and `.sfl4` of newer macOS versions |
| `~/Library/Application Support/com.apple.sharedfilelist/com.apple.LSSharedFileList.RecentApplications.sfl` | `privacy.recent_items` | 3 | Only shown. A trace, not space. Also `.sfl3` and `.sfl4` of newer macOS versions |
| `~/Library/Application Support/com.apple.sharedfilelist/com.apple.LSSharedFileList.RecentDocuments.sfl` | `privacy.recent_items` | 3 | Only shown. A trace, not space. Also `.sfl3` and `.sfl4` of newer macOS versions |
| `~/Library/Application Support/com.apple.sharedfilelist/com.apple.LSSharedFileList.RecentServers.sfl` | `privacy.recent_items` | 3 | Only shown. A trace, not space. Also `.sfl3` and `.sfl4` of newer macOS versions |
| `~/Library/Application Support/com.apple.sharedfilelist/com.apple.LSSharedFileList.RecentHosts.sfl` | `privacy.recent_items` | 3 | Only shown. A trace, not space. Also `.sfl3` and `.sfl4` of newer macOS versions |
| `~/Downloads/*.download` | `downloads.unfinished` | 2 | After 7 days, and only if nothing has it open |
| `~/Downloads/*.crdownload` | `downloads.unfinished` | 2 | After 7 days, and only if nothing has it open |
| `~/Downloads/*.part` | `downloads.unfinished` | 2 | After 7 days, and only if nothing has it open |
| `~/Library/Mail Downloads/*` | `apple_mail.old_downloads` | 2 | After 30 days |
| `~/Library/Containers/com.apple.mail/Data/Library/Mail Downloads/*` | `undust kept` | 3 | Only the size, because the path guard refuses the container of Mail |
| `$DARWIN_USER_TEMP_DIR/**` | `undust kept` | 4 | Only the size. The path guard refuses `/var/folders`, and macOS cleans it itself after 3 days |
| `$DARWIN_USER_CACHE_DIR/**` | `undust kept` | 4 | Only the size. The path guard refuses `/var/folders`, and macOS manages it itself |
| `~/**/.DS_Store` | left out | 4 | How the user arranged folders in Finder, a few kB each. Finding them means reading the whole home folder, and Finder writes them again at once |
| `~/Library/Messages/StickerCache/*` | `undust kept` | 4 | Only the size. The path guard refuses `~/Library/Messages` |
| `~/Library/Messages/Caches/Previews/Attachments/*` | `undust kept` | 4 | Only the size. The path guard refuses `~/Library/Messages` |
| `~/Library/Messages/Caches/Previews/StickerCache/*` | `undust kept` | 4 | Only the size. The path guard refuses `~/Library/Messages` |
| `~/Library/Application Support/CrashReporter/**` | `user.crash_reports` | 1 | After 30 days |
| `~/Library/Application Support/com.apple.idleassetsd/**` | `wallpaper.videos` | 2 | After 30 days, and only the videos. Also those in `com.apple.wallpaper/aerials/videos` |
| `~/Library/Saved Application State/*` | `user.saved_app_state` | 2 | By app, if it was not used for 30 days |
| `~/Library/Caches/com.apple.photoanalysisd` | `photos.analysis_cache` | 2 | |
| `~/Library/Caches/com.apple.akd` | `macos.account_caches` | 3 | Only shown. Nobody has checked that signing in survives it |
| `~/Library/Caches/com.apple.WebKit.Networking/*` | `macos.service_caches` | 2 | |
| `~/Library/DiagnosticReports/*` | `user.crash_reports` | 1 | After 30 days. Newer macOS versions use `~/Library/Logs/DiagnosticReports`, which is in the same rule |
| `~/Library/Caches/com.apple.QuickLook.thumbnailcache` | `quicklook.thumbnails` | 1 | Older macOS versions. `undust privacy` has the place of newer ones |
| `~/Library/Caches/Quick Look/*` | `quicklook.thumbnails` | 1 | Older macOS versions. `undust privacy` has the place of newer ones |
| `~/Library/Caches/com.apple.iconservices*` | `macos.icon_cache` | 1 | |
| `~/Library/IdentityCaches/*` | `macos.account_caches` | 3 | Only shown. Nobody has checked that signing in survives it |
| `~/Library/Suggestions/*` | `undust kept` | 4 | Only the size. A live database |
| `~/Library/Calendars/Calendar Cache` | `undust kept` | 4 | Only the size. A live database |
| `~/Library/Application Support/AddressBook/Sources/*/Photos.cache` | `undust kept` | 4 | Only the size, because it is next to the database of Contacts |
| `~/Library/Containers/com.apple.wallpaper.agent/Data/Library/Caches/*` | `wallpaper.caches` | 2 | |
| `~/Library/Containers/com.apple.mediaanalysisd/Data/Library/Caches/*` | `photos.analysis_cache` | 2 | |
| `~/Library/Containers/com.apple.mediaanalysisd/Data/tmp/*` | `photos.analysis_cache` | 2 | |
| `~/Library/Containers/com.apple.AppStore/Data/Library/Caches/*` | `app_store.cache` | 2 | |
| `~/Library/Containers/com.apple.configurator.xpc.InternetService/Data/tmp/*` | `apple_configurator.temp_files` | 2 | |
| `~/Library/Containers/com.apple.wallpaper.extension.aerials/Data/tmp/*` | `wallpaper.caches` | 2 | |
| `~/Library/Containers/com.apple.geod/Data/tmp/*` | `apple_maps.cache` | 2 | |
| `~/Library/Containers/com.apple.stocks/Data/Library/Caches/*` | `stocks.cache` | 2 | |
| `~/Library/Application Support/com.apple.wallpaper/aerials/thumbnails/*` | `wallpaper.caches` | 2 | |
| `~/Library/Caches/com.apple.helpd/*` | `macos.service_caches` | 2 | |
| `~/Library/Caches/GeoServices/*` | `apple_maps.cache` | 2 | |
| `~/Library/Containers/com.apple.AvatarUI.AvatarPickerMemojiPicker/Data/Library/Caches/*` | `macos.service_caches` | 2 | |
| `~/Library/Containers/com.apple.AMPArtworkAgent/Data/Library/Caches/*` | `apple_music.artwork_cache` | 2 | |
| `~/Library/Containers/com.apple.CoreDevice.CoreDeviceService/Data/Library/Caches/*` | `xcode.device_service_cache` | 2 | |
| `~/Library/Containers/com.apple.NeptuneOneExtension/Data/Library/Caches/*` | `apple_intelligence.caches` | 2 | |
| `~/Library/Containers/com.apple.AppleMediaServicesUI.UtilityExtension/Data/tmp/*` | `macos.service_caches` | 2 | |
| `~/Library/Caches/com.apple.AppleMediaServices/*` | `macos.service_caches` | 2 | |
| `~/Library/Caches/com.apple.duetexpertd/*` | `siri.caches` | 2 | Also those of dictation and spoken text |
| `~/Library/Caches/com.apple.parsecd/*` | `siri.caches` | 2 | Also those of dictation and spoken text |
| `~/Library/Caches/com.apple.python/*` | `macos.service_caches` | 2 | |
| `~/Library/Caches/com.apple.e5rt.e5bundlecache/*` | `apple_intelligence.caches` | 2 | |
| `~/Library/Containers/*/Data/Library/Caches/*` | partly `undust scan` | 1 | `undust scan` lists folders of 200 MB or more that no rule knows, with their app. Missing: cleaning them. A rule for all apps is refused on purpose, because not all of them can make it again. One rule per app, or a list of apps |
| `~/Library/Group Containers/*/Logs/*` | `user.old_container_logs` | 1 | After 30 days, and only what is a log by its name. Also the logs in `~/Library/Containers` |
| `~/Library/Group Containers/*/Library/Logs/*` | `user.old_container_logs` | 1 | After 30 days, and only what is a log by its name. Also the logs in `~/Library/Containers` |
| `~/Library/Group Containers/*/tmp/*` | partly `undust scan` | 2 | `undust scan` lists folders of 200 MB or more that no rule knows, with their app. Missing: cleaning them. A rule for all apps is refused on purpose, because apps share data here that they cannot make again. One rule per app, or a list of apps |
| `~/Library/Group Containers/*/Library/tmp/*` | partly `undust scan` | 2 | `undust scan` lists folders of 200 MB or more that no rule knows, with their app. Missing: cleaning them. A rule for all apps is refused on purpose, because apps share data here that they cannot make again. One rule per app, or a list of apps |
| `~/Library/Group Containers/*/Caches/*` | partly `undust scan` | 2 | `undust scan` lists folders of 200 MB or more that no rule knows, with their app. Missing: cleaning them. A rule for all apps is refused on purpose, because apps share data here that they cannot make again. One rule per app, or a list of apps |
| `~/Library/Group Containers/*/Library/Caches/*` | partly `undust scan` | 2 | `undust scan` lists folders of 200 MB or more that no rule knows, with their app. Missing: cleaning them. A rule for all apps is refused on purpose, because apps share data here that they cannot make again. One rule per app, or a list of apps |
| `/Volumes/<disk>/.TemporaryItems` | `undust kept` | 4 | Only the size. The path guard refuses hidden folders at the top of a disk |
| `/Volumes/<disk>/.Trashes` | `undust kept` | 3 | Only the size of what the user deleted. Finder empties it |
| `/Volumes/<disk>/**/.DS_Store` | left out | 4 | The same on other disks. No rule may look on other disks, and there is almost no space to gain |
| `/Volumes/<disk>/**/._*` | left out | 4 | `._` files hold tags and other attributes on disks that are not APFS. Without them, those are lost. Almost no space to gain |
| `~/Library/Application Support/*/Code Cache/*` | partly `notion.cache`, `signal.cache`, `linear.cache`, `element.cache`, `mattermost.cache`, `clickup.cache`, `loom.cache`, `undust scan` | 1 | And the apps in App caches and Developer. `undust scan` lists folders of 200 MB or more that no rule knows, with their app. Missing: cleaning every other app. A rule for all is refused on purpose: the folder can belong to a program that is not built on Chromium, or that runs without having it open |
| `~/Library/Application Support/*/GPUCache/*` | `web_apps.gpu_caches` | 1 | |
| `~/Library/Application Support/*/DawnCache/*` | `web_apps.gpu_caches` | 1 | |
| `~/Library/Application Support/*/GrShaderCache/*` | `web_apps.gpu_caches` | 1 | |
| `~/Library/Application Support/*/GraphiteDawnCache/*` | `web_apps.gpu_caches` | 1 | |
| `~/Library/Application Support/*/DawnGraphiteCache/*` | `web_apps.gpu_caches` | 1 | |
| `~/Library/Application Support/*/DawnWebGPUCache/*` | `web_apps.gpu_caches` | 1 | |
| `~/Library/Application Support/*/Crashpad/completed/*` | `web_apps.crash_dumps` | 1 | After 30 days |
| `~/Library/Application Support/*/Cache/*` | partly `notion.cache`, `signal.cache`, `linear.cache`, `element.cache`, `mattermost.cache`, `clickup.cache`, `loom.cache`, `undust scan` | 1 | And the apps in App caches and Developer. `undust scan` lists folders of 200 MB or more that no rule knows, with their app. Missing: cleaning every other app. A rule for all is refused on purpose: the folder can belong to a program that is not built on Chromium, or that runs without having it open |
| `~/Library/Application Support/*/CachedData/*` | partly `vscode.cache`, `undust scan` | 1 | Only editors have it. `undust scan` lists folders of 200 MB or more that no rule knows, with their app. Missing: cleaning every other editor built on VS Code |
| `~/Library/Group Containers/group.com.apple.contentdelivery/Logs/*` | `transporter.logs` | 1 | After 30 days |
| `~/Library/Group Containers/group.com.apple.contentdelivery/Library/Logs/*` | `transporter.logs` | 1 | After 30 days |
| `~/Library/iTunes/iPhone Software Updates/*.ipsw` | `ios.firmware` | 2 | 5 to 10 GB each |
| `~/Library/iTunes/iPad Software Updates/*.ipsw` | `ios.firmware` | 2 | 5 to 10 GB each |
| `~/Library/iTunes/iPod Software Updates/*.ipsw` | `ios.firmware` | 2 | 5 to 10 GB each |
| `~/Library/Group Containers/*.group.com.apple.configurator/**/*.ipsw` | `ios.firmware` | 2 | 5 to 10 GB each |
| `~/Library/Application Support/MobileSync/Backup` | `ios.device_backups` | 3 | One item for each backup. The user deletes them in Finder |
| `~/Library/Mail` | `undust kept` | 3 | Mole only shows it too |
| `~/Library/Updates` | `macos.downloaded_updates` | 4 | Mole only shows it |
| `~/Library/Developer/Xcode/Archives` | `xcode.archives` | 3 | Mole only shows it |
| `~/.lmstudio/models` | `lm_studio.models` | 3 | Mole only shows it. `undust models` removes single ones |
| `~/OrbStack` | `containers.vm_disks` | 4 | Mole only shows it. The folder shows what is in the disk of OrbStack, so Undust measures the disk |
| `~/.lima` | `containers.vm_disks` | 4 | Mole only shows it. Also the disks of Colima |
| `~/Library/pnpm/store` | `pnpm.store` | 2 | Mole only shows it |
| `docker system df` | `docker.build_cache`, `undust report` | 2 | Section `docker` of `undust report` has images, containers and volumes, volumes as tier 3 because they can hold databases |
| `~/Library/Caches/{com,org,net,io}.* (app is gone)` | `undust uninstall` | 2 | With `--orphans`, and in more folders than Mole |
| `~/Library/Logs/{com,org,net,io}.* (app is gone)` | `undust uninstall` | 2 | With `--orphans`, and in more folders than Mole |
| `~/Library/Saved Application State/*.savedState (app is gone)` | `undust uninstall` | 2 | With `--orphans`, and in more folders than Mole |
| `~/Library/Application Support/Claude/**/*.bundle (app is gone)` | `claude_desktop.work` | 3 | Only shown, whether the app is gone or not |
| `~/Library/Containers/*com.macpaw.CleanMyMac*` | `undust uninstall` | 2 | With `--orphans`, once CleanMyMac is gone, like the container of any app that is gone. macOS may refuse to remove it |

## System

From `system.sh`, and what the other files do in `/Library`. Mole asks for an administrator password for nearly all of it.

| Mole target | Undust | Tier | Note |
|---|---|---|---|
| `/Library/Application Support/com.apple.idleassetsd/Customer/**` | `system.screen_saver_videos` | 2 | Shown only, because it needs an administrator. Often several GB |
| `/Library/Apple/usr/share/rosetta/rosetta_update_bundle` | `undust kept` | 4 | Only the size. The path guard refuses `/Library/Apple` |
| `~/Library/Caches/com.apple.rosetta.update` | `macos.service_caches` | 2 | |
| `~/Library/Caches/com.apple.amp.mediasevicesd` | `macos.service_caches` | 2 | The name is misspelled in Mole, so it probably matches nothing |
| `/Library/Caches/**/*.cache` | `system.old_cache_files` | 2 | Shown only, because it needs an administrator. After 7 days |
| `/Library/Caches/**/*.tmp` | `system.old_cache_files` | 2 | Shown only, because it needs an administrator. After 7 days |
| `/Library/Caches/**/*.log` | `system.old_cache_files` | 2 | Shown only, because it needs an administrator. After 7 days |
| `/private/tmp/*` | `system.old_temp_files` | 3 | Shown only, after 7 days. Sockets and locks of running programs are here, and Undust cannot tell them apart |
| `/private/var/tmp/*` | `system.old_temp_files` | 3 | Shown only, after 7 days. Sockets and locks of running programs are here, and Undust cannot tell them apart |
| `/Library/Logs/DiagnosticReports/*` | `system.crash_reports` | 2 | Shown only, because it needs an administrator. After 7 days |
| `/private/var/log/**/*.log` | `system.old_logs` | 2 | Shown only, because it needs an administrator. After 7 days. Also logs in `/Library/Logs` |
| `/private/var/log/**/*.gz` | `system.old_logs` | 2 | Shown only, because it needs an administrator. After 7 days. Also logs in `/Library/Logs` |
| `/private/var/log/**/*.asl` | `system.old_logs` | 2 | Shown only, because it needs an administrator. After 7 days. Also logs in `/Library/Logs` |
| `/Library/Logs/Adobe/**` | `adobe.system_logs` | 2 | Shown only, because it needs an administrator. After 7 days |
| `/Library/Logs/CreativeCloud/**` | `adobe.system_logs` | 2 | Shown only, because it needs an administrator. After 7 days |
| `/Library/Logs/adobegc.log` | `adobe.system_logs` | 2 | Shown only, because it needs an administrator. After 7 days |
| `/Library/Updates/*` | `undust kept` | 4 | Only the size. An update may be waiting in it |
| `/macOS Install Data` | `macos.install_leftovers` | 2 | Shown only, because it needs an administrator. After 14 days |
| `/Applications/Install macOS*.app` | `macos.installer_apps` | 2 | Shown only, because it needs an administrator. After 14 days, 12 to 17 GB each. Missing in comparison: Mole keeps the installer of the current version |
| `/private/var/folders/*/*/X/*.code_sign_clone` | `undust kept` | 4 | Only the size. Clones that take almost no space, gone after a restart |
| `/Library/Caches/com.apple.iconservices.store` | `system.icon_cache` | 2 | Shown only, because it needs an administrator. |
| `/private/var/folders/*/*/C/*/com.apple.gpuarchiver` | `undust kept` | 4 | Only the size. Apps would have to make them again |
| `/private/var/folders/*/*/C/*/com.apple.metal` | `undust kept` | 4 | Only the size. Apps would have to make them again |
| `/private/var/folders/*/*/C/*/com.apple.metalfe` | `undust kept` | 4 | Only the size. Apps would have to make them again |
| `/private/var/db/diagnostics/**` | `undust kept` | 4 | Only the size. The unified log, which macOS limits itself |
| `/private/var/db/DiagnosticPipeline/**` | `undust kept` | 4 | Only the size. The unified log, which macOS limits itself |
| `/private/var/db/powerlog/**` | `undust kept` | 4 | Only the size. Battery statistics |
| `/private/var/db/reportmemoryexception/MemoryLimitViolations/**` | `undust kept` | 4 | Only the size |
| `tmutil delete /Volumes/*/Backups.backupdb/**/*.inProgress` | `undust kept` | 3 | Only the size, of other disks that are not APFS. The path guard refuses `Backups.backupdb`, and only `tmutil` may remove it, as an administrator |
| `tmutil listlocalsnapshots /` | `undust report` | 3 | Section `snapshots`. Tells Time Machine's apart from those of macOS updates, and never suggests deleting the latter |
| `/Library/LaunchDaemons/*.plist (app is gone)` | partly `undust audit` | 2 | Shown with the reason. Missing: removing it needs an administrator |
| `/Library/LaunchAgents/*.plist (app is gone)` | partly `undust audit` | 2 | Shown with the reason. Missing: removing it needs an administrator |
| `/Library/PrivilegedHelperTools/* (app is gone)` | partly `undust report` | 2 | Section `startup`: tier 2 if no installed app brings it and no launch daemon starts it. Missing: removing it, which needs an administrator |

## Browsers

From `user.sh`. The folders in `Application Support` are browser profiles, with passwords, cookies and history next to the caches.

| Mole target | Undust | Tier | Note |
|---|---|---|---|
| `/Applications/Google Chrome.app/Contents/Frameworks/*/Versions/*` | `browser.chrome.old_versions` | 2 | Shown only, without the newest and the one `Current` leads to (`keep_newest`). Changing a signed app needs care |
| `~/Applications/Google Chrome.app/Contents/Frameworks/*/Versions/*` | `browser.chrome.old_versions` | 2 | Shown only, without the newest and the one `Current` leads to (`keep_newest`). Changing a signed app needs care |
| `/Applications/Microsoft Edge.app/Contents/Frameworks/*/Versions/*` | `browser.edge.old_versions` | 2 | Shown only, without the newest and the one `Current` leads to (`keep_newest`). Changing a signed app needs care |
| `~/Applications/Microsoft Edge.app/Contents/Frameworks/*/Versions/*` | `browser.edge.old_versions` | 2 | Shown only, without the newest and the one `Current` leads to (`keep_newest`). Changing a signed app needs care |
| `~/Library/Application Support/Microsoft/EdgeUpdater/apps/msedge-stable/<version>` | `browser.edge.updater_versions` | 2 | Without the newest (`keep_newest`) |
| `/Applications/Brave Browser.app/Contents/Frameworks/*/Versions/*` | `browser.brave.old_versions` | 2 | Shown only, without the newest and the one `Current` leads to (`keep_newest`). Changing a signed app needs care |
| `~/Applications/Brave Browser.app/Contents/Frameworks/*/Versions/*` | `browser.brave.old_versions` | 2 | Shown only, without the newest and the one `Current` leads to (`keep_newest`). Changing a signed app needs care |
| `~/Library/Caches/com.apple.Safari/*` | `browser.safari.cache` | 3 | Shown with its size. The user empties it in Safari |
| `~/Library/Caches/Google/Chrome/*` | partly `browser.chrome.cache` | 1 | Missing: anything but `Cache` and `Code Cache` of each profile |
| `~/Library/Application Support/Google/Chrome/*/Application Cache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Google/Chrome/*/Code Cache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Google/Chrome/*/GPUCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Google/Chrome/*/DawnCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Google/Chrome/*/GrShaderCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Google/Chrome/*/GraphiteDawnCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Google/Chrome/component_crx_cache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Google/Chrome/ShaderCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Google/Chrome/GrShaderCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Google/Chrome/GraphiteDawnCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Google/Chrome/Crashpad/completed/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Google/GoogleUpdater/crx_cache/*` | `google_updater.downloads` | 2 | Tier 2, as for other downloaded updates |
| `~/Library/Application Support/Google/GoogleUpdater/*.old` | `google_updater.downloads` | 2 | Tier 2, as for other downloaded updates |
| `~/Library/Caches/Chromium/*` | partly `browser.chromium.cache` | 1 | Missing: anything but `Cache` and `Code Cache` of each profile |
| `~/.cache/puppeteer/*` | `system.protected_caches` | 4 | Test tools run these browsers |
| `~/Library/Caches/com.microsoft.edgemac/*` | `browser.edge.cache` | 1 |  |
| `~/Library/Caches/company.thebrowser.Browser/*` | `browser.arc.cache` | 1 |  |
| `~/Library/Application Support/Arc/*/Code Cache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Arc/*/GPUCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Arc/*/DawnCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Arc/*/GrShaderCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Arc/*/GraphiteDawnCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Arc/ShaderCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Arc/GrShaderCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Arc/GraphiteDawnCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Arc/Crashpad/completed/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Arc/User Data/*/Code Cache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Arc/User Data/*/GPUCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Arc/User Data/*/DawnCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Arc/User Data/*/GrShaderCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Arc/User Data/*/GraphiteDawnCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Arc/User Data/ShaderCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Arc/User Data/GrShaderCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Arc/User Data/GraphiteDawnCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Arc/User Data/component_crx_cache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Arc/User Data/extensions_crx_cache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Arc/User Data/Crashpad/completed/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Caches/company.thebrowser.dia/*` | `browser.dia.cache` | 1 |  |
| `~/Library/Caches/BraveSoftware/Brave-Browser/*` | partly `browser.brave.cache` | 1 | Missing: anything but `Cache` and `Code Cache` of each profile |
| `~/Library/Application Support/BraveSoftware/Brave-Browser/*/Application Cache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/BraveSoftware/Brave-Browser/*/Code Cache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/BraveSoftware/Brave-Browser/*/GPUCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/BraveSoftware/Brave-Browser/*/DawnCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/BraveSoftware/Brave-Browser/*/GrShaderCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/BraveSoftware/Brave-Browser/*/GraphiteDawnCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/BraveSoftware/Brave-Browser/component_crx_cache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/BraveSoftware/Brave-Browser/ShaderCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/BraveSoftware/Brave-Browser/GrShaderCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/BraveSoftware/Brave-Browser/GraphiteDawnCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/BraveSoftware/Brave-Browser/Crashpad/completed/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Caches/net.imput.helium/*` | `browser.helium.cache` | 1 |  |
| `~/Library/Application Support/net.imput.helium/*/GPUCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/net.imput.helium/component_crx_cache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/net.imput.helium/extensions_crx_cache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/net.imput.helium/GrShaderCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/net.imput.helium/GraphiteDawnCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/net.imput.helium/ShaderCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/net.imput.helium/*/Application Cache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Caches/Yandex/YandexBrowser/*` | partly `browser.yandex.cache` | 1 | Missing: anything but `Cache` and `Code Cache` of each profile |
| `~/Library/Application Support/Yandex/YandexBrowser/ShaderCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Yandex/YandexBrowser/GrShaderCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Yandex/YandexBrowser/GraphiteDawnCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Yandex/YandexBrowser/*/GPUCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Caches/Firefox/*` | partly `browser.firefox.cache` | 1 | Missing: anything but `cache2` and `startupCache` of each profile |
| `~/Library/Caches/com.operasoftware.Opera/*` | `browser.opera.cache` | 1 |  |
| `~/Library/Caches/com.vivaldi.Vivaldi/*` | `browser.vivaldi.cache` | 1 |  |
| `~/Library/Application Support/Vivaldi/*/Code Cache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Vivaldi/*/GPUCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Vivaldi/*/DawnCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Vivaldi/*/GrShaderCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Vivaldi/*/GraphiteDawnCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Vivaldi/ShaderCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Vivaldi/GrShaderCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Vivaldi/GraphiteDawnCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Vivaldi/Crashpad/completed/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Caches/Comet/*` | `browser.comet.cache` | 1 |  |
| `~/Library/Caches/com.kagi.kagimacOS/*` | `browser.orion.cache` | 1 |  |
| `~/Library/Caches/zen/*` | `browser.zen.cache` | 1 |  |
| `~/Library/Application Support/Firefox/Profiles/*/cache2/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Caches/com.tencent.QQBrowser3/*` | `browser.qq.cache` | 1 |  |
| `~/Library/Application Support/QQBrowser3/*/Code Cache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/QQBrowser3/*/GPUCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/QQBrowser3/ShaderCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/QQBrowser3/GrShaderCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/QQBrowser3/GraphiteDawnCache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/QQBrowser3/component_crx_cache/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/QQBrowser3/Crashpad/completed/*` | `undust report` | 2 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by profile, and only the browser empties it |
| `~/Library/Application Support/Google/Chrome/*/Service Worker/CacheStorage/*` | `undust report` | 3 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by website. Some websites keep work in it |
| `~/Library/Application Support/Arc/*/Service Worker/CacheStorage/*` | `undust report` | 3 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by website. Some websites keep work in it |
| `~/Library/Application Support/Arc/User Data/*/Service Worker/CacheStorage/*` | `undust report` | 3 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by website. Some websites keep work in it |
| `~/Library/Application Support/BraveSoftware/Brave-Browser/*/Service Worker/CacheStorage/*` | `undust report` | 3 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by website. Some websites keep work in it |
| `~/Library/Application Support/Vivaldi/*/Service Worker/CacheStorage/*` | `undust report` | 3 | Blocked: the path guard refuses the profiles. `undust report --read-profiles` measures it by website. Some websites keep work in it |

## Purge

From `purge_shared.sh`, `project.sh`, `caches.sh` and `bin/purge.sh`: build artifacts in the user's projects. Mole looks in `~/www`, `~/dev`, `~/Projects`, `~/GitHub`, `~/Code`, `~/Workspace`, `~/Repos`, `~/Development` and `~/Library/CloudStorage`, and in folders with a project file in the home folder. Undust looks in the folders that `undust purge --help` names and in those the user adds. If there is none of them, the list looks into the folders that seem to hold projects, and `--pick` asks first; `--yes` never cleans there.

| Mole target | Undust | Tier | Note |
|---|---|---|---|
| `<project>/**/.next/cache/*` | partly `undust purge` | 2 | Only together with all of `.next`, so not while the project is in use |
| `<project>/**/__pycache__` | `undust purge` | 2 | Not inside of a virtual environment |
| `<project>/**/.dart_tool` | `undust purge` | 2 | Next to a `pubspec.yaml` |
| `<project>/**/build` | `undust purge` | 2 | Only next to a project file. Some projects keep their own scripts in a folder of this name |
| `<project>/**/node_modules` | `undust purge` | 2 | Next to a `package.json` |
| `<project>/**/target` | partly `undust purge` | 2 | Next to a `Cargo.toml`. Missing: next to a `pom.xml` |
| `<project>/**/dist` | `undust purge` | 2 | Only next to a project file. May be under version control |
| `<project>/**/venv` | `undust purge` | 2 | Only with a `pyvenv.cfg` in it |
| `<project>/**/.venv` | `undust purge` | 2 | Only with a `pyvenv.cfg` in it |
| `<project>/**/.pytest_cache` | `undust purge` | 2 | |
| `<project>/**/.mypy_cache` | `undust purge` | 2 | |
| `<project>/**/.tox` | `undust purge` | 2 | |
| `<project>/**/.nox` | `undust purge` | 2 | |
| `<project>/**/.ruff_cache` | `undust purge` | 2 | |
| `<project>/**/.gradle` | `undust purge` | 2 | Of a project, never `~/.gradle` |
| `<project>/**/.next` | `undust purge` | 2 | |
| `<project>/**/.nuxt` | `undust purge` | 2 | |
| `<project>/**/.output` | `undust purge` | 2 | Only next to a `package.json` |
| `<project>/**/vendor` | `undust purge` | 2 | Only next to a `composer.json`. Go and Rails projects keep it under version control |
| `<project>/**/bin` | `undust purge` | 2 | Only next to a .NET project file, and with `Debug` or `Release` in it |
| `<project>/**/obj` | `undust purge` | 2 | Only next to a .NET project file |
| `<project>/**/.turbo` | `undust purge` | 2 | |
| `<project>/**/.parcel-cache` | `undust purge` | 2 | |
| `<project>/**/.zig-cache` | `undust purge` | 2 | |
| `<project>/**/zig-out` | `undust purge` | 2 | Next to a `build.zig` |
| `<project>/**/.angular` | `undust purge` | 2 | |
| `<project>/**/.svelte-kit` | `undust purge` | 2 | |
| `<project>/**/.astro` | `undust purge` | 2 | |
| `<project>/**/coverage` | `undust purge` | 2 | Only next to a project file. May be source code |
| `<project>/**/DerivedData` | `undust purge` | 2 | Of a project, never the one of Xcode |
| `<project>/**/Pods` | `undust purge` | 2 | Next to a `Podfile`. May be under version control |
| `<project>/**/.cxx` | `undust purge` | 2 | Next to a `build.gradle` |
| `<project>/**/.expo` | `undust purge` | 2 | Of a project, never `~/.expo` |
| `<project>/**/.build` | `undust purge` | 2 | Next to a `Package.swift` |
| `<project>/**/<folder with CACHEDIR.TAG>` | `undust purge` | 3 | Only shown. People also use this file to keep a folder out of their backups |

## Installers

From `bin/installer.sh`: disk images, packages and archives, two levels deep. A zip counts only with an app or installer in it. `undust installers` does the same in `~/Downloads` and `~/Desktop`.

| Mole target | Undust | Tier | Note |
|---|---|---|---|
| `~/Downloads/**/*.{dmg,pkg,mpkg,iso,xip,zip}` | `undust installers` | 2 | Tier 1 if this Mac has what is in it. Also `.ipsw` and unfinished downloads, which stay. Not while an image is mounted |
| `~/Desktop/**/*.{dmg,pkg,mpkg,iso,xip,zip}` | `undust installers` | 2 | The same. Single files go through the guard for picked files, as in `undust large` |
| `~/Documents/**/*.{dmg,pkg,mpkg,iso,xip,zip}` | partly `undust installers` | 2 | Only files right in `~/Documents`. Missing on purpose: folders in it, which are somebody's work |
| `~/Public/**/*.{dmg,pkg,mpkg,iso,xip,zip}` | partly `undust installers` | 3 | Only shown, as tier 3: others in the network may use it. Missing: folders more than one level deep |
| `~/Library/Downloads/**/*.{dmg,pkg,mpkg,iso,xip,zip}` | partly `undust installers` | 4 | Only shown: the guard for picked files refuses all of `~/Library`. Missing: folders more than one level deep |
| `/Users/Shared/**/*.{dmg,pkg,mpkg,iso,xip,zip}` | partly `undust installers` | 3 | Only shown, as tier 3: others on this Mac may need the file. Missing: folders more than one level deep |
| `/Users/Shared/Downloads/**/*.{dmg,pkg,mpkg,iso,xip,zip}` | partly `undust installers` | 3 | The same |
| `~/Library/Caches/Homebrew/**/*.{dmg,pkg,mpkg,iso,xip,zip}` | `homebrew.cache` | 1 | `brew cleanup` empties the folder |
| `~/Library/Mobile Documents/com~apple~CloudDocs/Downloads/**/*.{dmg,pkg,mpkg,iso,xip,zip}` | partly `undust installers` | 4 | Only shown: the path guard refuses `~/Library/Mobile Documents`, and iCloud would remove the file from other devices too. Missing: folders more than one level deep |
| `~/Library/Containers/com.apple.mail/Data/Library/Mail Downloads/**/*.{dmg,pkg,mpkg,iso,xip,zip}` | `undust installers` | 4 | Only shown. The path guard refuses `~/Library/Containers/com.apple.mail`. The same for the old place, `~/Library/Mail Downloads` |
| `~/Library/Application Support/Telegram Desktop/**/*.{dmg,pkg,mpkg,iso,xip,zip}` | partly `undust installers` | 4 | Only shown: the guard for picked files refuses all of `~/Library`. Missing: folders more than one level deep |
| `~/Downloads/Telegram Desktop/**/*.{dmg,pkg,mpkg,iso,xip,zip}` | `undust installers` | 2 | Received files, so only installers |

## Optimize

From `lib/optimize/tasks.sh`, `lib/optimize/maintenance.sh` and `bin/optimize.sh`. Most of it repairs something and frees no space.

| Mole target | Undust | Tier | Note |
|---|---|---|---|
| `dscacheutil -flushcache` | `undust optimize` | 2 | Task `dns`. Frees nothing, and needs an administrator |
| `killall -HUP mDNSResponder` | `undust optimize` | 2 | Second half of the task `dns` |
| `qlmanage -r cache` | `undust optimize`, `undust privacy` | 2 | Task `quick-look`. `undust privacy` shows the size |
| `~/Library/Caches/com.apple.iconservices.store` | `macos.icon_cache` | 1 | |
| `~/Library/Caches/com.apple.iconservices` | `macos.icon_cache` | 1 | |
| `~/Library/Saved Application State/**/*.savedState` | `user.saved_app_state` | 2 | After 30 days |
| `~/Library/Preferences/com.apple.LaunchServices.QuarantineEventsV2` | `privacy.download_history` | 3 | `undust privacy` moves the file to the Trash if the user asks. Mole empties it |
| `~/Library/Mail/V*/MailData/Envelope Index*` | `undust kept` | 4 | Only the size: the path guard refuses `~/Library/Mail`. A live database, which Mole makes smaller with `VACUUM`. Undust never writes into one |
| `~/Library/Messages/chat.db` | `undust kept` | 4 | Only the size: the path guard refuses `~/Library/Messages`. A live database, which Mole makes smaller with `VACUUM` |
| `~/Library/Safari/History.db` | `undust kept` | 4 | Only the size: the path guard refuses `~/Library/Safari`. A live database, which Mole makes smaller with `VACUUM` |
| `~/Library/Safari/TopSites.db` | `undust kept` | 4 | The same, with the history |
| `lsregister -gc` | `undust optimize` | 2 | Task `launch-services`. Repairs "Open with", and frees nothing |
| `lsregister -r -f -domain local -domain user -domain system` | `undust optimize` | 2 | Second half of the task `launch-services`. Takes minutes |
| `purge` | `undust optimize`, `undust mem` | 2 | Task `memory`, only if the user names it. Needs an administrator. `undust mem free` ends idle processes instead |
| `route -n flush` | left out | 4 | Not a cleanup, and frees nothing. Can cut VPNs and connections. Needs an administrator. `undust optimize --left-out` says why |
| `arp -a -d` | left out | 4 | Not a cleanup, and frees nothing. Can cut connections. Needs an administrator. `undust optimize --left-out` says why |
| `diskutil resetUserPermissions / <user>` | left out | 4 | Not a cleanup, and frees nothing. Changes permissions in the whole home folder, also those set on purpose. `undust optimize --left-out` says why |
| `mdutil -E /` | `undust optimize` | 2 | Task `spotlight`, only if the user names it. Builds the search index again, which takes hours. Needs an administrator |
| `defaults write com.apple.spotlight EnabledPreferenceRules` | left out | 4 | Not a cleanup, and frees nothing. Rewrites settings of Spotlight in a format that Apple does not document |
| `killall Dock` | `undust optimize` | 2 | Task `dock`. Frees nothing |
| `defaults write com.apple.desktopservices DSDontWrite{Network,USB}Stores` | left out | 4 | Not a cleanup, and frees nothing. Changes a setting of Finder for good |
| `~/Library/LaunchAgents/*.plist (program is gone)` | `undust uninstall` | 2 | With `--orphans`. `undust audit` shows it too |
| `periodic daily weekly monthly` | `undust optimize` | 2 | Task `periodic`. macOS 26 does not have it any more. Needs an administrator |
| `~/Library/Application Support/com.apple.sharedfilelist/**/*.{sfl2,sfl3} (damaged)` | `undust optimize` | 3 | Only named, in the list of settings files that cannot be read. Finder favourites and recent items. Undust never removes them |
| `$DARWIN_USER_DIR/com.apple.notificationcenter/db2/db` | `undust kept` | 4 | Only the size: the path guard refuses `/var/folders`. A live database, and writing into it is not a cleanup |
| `diskutil verifyVolume /` | left out | 4 | Not a cleanup, and frees nothing. Mole has it off by default, because it can freeze the Mac. Disk Utility does it |
| `~/Library/Application Support/Knowledge/knowledgeC.db` | `macos.activity_database` | 4 | Kept with its write-ahead log. Mole deletes that log, which can damage the live database |
| `login items (app is gone)` | `undust audit` | 3 | Mole only shows it |
| `~/Library/Preferences/*.plist (damaged)` | `undust optimize` | 3 | Only named, in the list of settings files that cannot be read. That is no proof that one is useless, so Undust never removes them |
| `~/Library/Preferences/ByHost/**/*.plist (damaged)` | `undust optimize` | 3 | The same |

## Audit requirements

The second list. What each of them means is in [skill-categories.md](reference/skill-categories.md). [`undust report`](REPORT.md) goes through all of them in one read-only look. A section named in a note is for `undust report --section`.

## 1. Measure

| Requirement | Undust | Tier | Note |
|---|---|---|---|
| Free space of the disk | `undust report`, `undust stats` | - | The first line of the report |
| Sizes of the home folder, `~/Library`, `/Library`, `/private/var` and the folders of developer tools | `undust report` | - | Section `measure`. Also `/Applications` and Homebrew. `undust lens` goes into any folder |
| Look into large folders without counting anything twice | `undust report`, `undust lens` | - | Three levels deep in the report. Clones and hard links count once |
| Say what macOS calls "System Data" | `undust report` | - | Section `measure`, with the largest parts that Undust knows |

## 2. Snapshots

| Requirement | Undust | Tier | Note |
|---|---|---|---|
| List local Time Machine snapshots | `undust report` | 3 | Section `snapshots`, from `tmutil listlocalsnapshots /`. macOS does not say how large they are |
| List snapshots of macOS updates apart from those | `undust report` | 4 | Named `com.apple.os.update-...`. Never suggested for removal |
| Deleting a Time Machine snapshot as a decision of its own | `undust report` | 3 | The report explains what they are and that macOS removes them itself. Undust has no command that deletes one |

## 3. Browsers

| Requirement | Undust | Tier | Note |
|---|---|---|---|
| Caches of pages and code by profile: Chrome, Brave, Edge, Arc, Firefox | `browser.chrome.cache`, `browser.brave.cache`, `browser.edge.cache`, `browser.arc.cache`, `browser.firefox.cache` | 1 | |
| Safari's cache | `browser.safari.cache` | 3 | Shown with its size. The user empties it in Safari |
| Caches for graphics and website icons in the profile | `undust report` | 2 | Section `browsers`, with `--read-profiles`. Only the size: the path guard refuses profiles, so the browser has to empty them |
| Offline data, IndexedDB and local storage, by website | `undust report` | 3 | With `--read-profiles`. Only the name of the host. Chromium keeps the local storage of all websites in one database, so that is one number |
| Extensions and the data they store | `undust report`, `undust extensions` | 3 | Program and data apart. What looks like a wallet is tier 4, and download managers and script managers are listed by themselves |
| History and cookies | `undust report`, `undust privacy` | 4 | Only sizes, and only if the user agrees |
| Saved passwords and open sessions | `undust report` | 4 | Only sizes, with `--read-profiles`. Safari's passwords are in the keychain |

## 4. Package stores

| Requirement | Undust | Tier | Note |
|---|---|---|---|
| Stores that their own tool empties: Homebrew, npm, pip, Go builds | `homebrew.cache`, `npm.cache`, `pip.cache`, `go.build_cache` | 1 | |
| pnpm's store | `pnpm.store` | 2 | One item for each store version (v3, v10, …) in all three places. `pnpm store prune` keeps what projects use and only prunes the store of the installed pnpm. The size is what removing gives back; the part projects share is shown next to it |
| Stores without a good command: Cargo, Yarn 1 | `cargo.registry`, `yarn.cache` | 1 | To the Trash |
| Gradle's downloads | `gradle.caches` | 2 | |
| Stores of other tools that fill again by themselves | `uv.cache`, `bun.cache`, `corepack.cache`, `mise.cache`, `conda.downloads`, `poetry.cache`, `composer.cache`, `scala.downloads`, `swiftpm.cache`, `cocoapods.cache`, `ruby.downloads` | 1 | uv empties its own, the others go to the Trash. More rows are in Developer |
| Stores that projects use directly: Go modules, NuGet, Yarn 2 and later, Dart | `go.module_cache`, `nuget.packages`, `yarn.berry_cache`, `dart.packages` | 2 | Projects need an install or restore afterwards |
| Stores with packages of the user | `maven.repository` | 3 | Review only |
| Versions of languages and tools, apart from the stores | `rustup.toolchains`, `node.versions`, `python.versions`, `ruby.versions`, `java.versions`, `mise.tools`, `conda.environments`, `python.environments` | 3 | Review only, because a project may need one that nothing else does. The one in use stays because all stay |
| Versions that are downloaded again when a project asks for them | `gradle.wrapper_dists`, `android.sdk` | 2 | The Android SDK is only shown: its own manager removes parts of it |
| Installed packages in projects, apart from the stores | `undust purge` | 2 | |

## 5. Build outputs

| Requirement | Undust | Tier | Note |
|---|---|---|---|
| Results of builds in Xcode | `xcode.derived_data` | 1 | |
| Search indexes of JetBrains IDEs | `jetbrains.caches` | 1 | |
| Build folders in projects | `undust purge` | 2 | |
| Release archives and debug symbols stay | `xcode.archives` | 3 | Review only |
| Debug symbols of connected devices | `xcode.device_support` | 2 | Of versions that did not change for 90 days |

## 6. Docker

| Requirement | Undust | Tier | Note |
|---|---|---|---|
| Build cache | `docker.build_cache` | 2 | `docker builder prune` |
| Images, containers and volumes, each with its size | `undust report` | 3 | Section `docker`, from `docker system df`. Images are tier 2. Only of an engine on this Mac. Nothing is pruned |
| The virtual disk stays | `docker.vm_disk` | 4 | Shown with its size |
| Caches and logs of the app itself | `docker.desktop_cache`, `docker.desktop_logs` | 1 | |
| The disks of OrbStack, Colima, Lima and Podman stay | `containers.vm_disks` | 4 | Like `docker.vm_disk` |

## 7. Simulators

| Requirement | Undust | Tier | Note |
|---|---|---|---|
| Downloaded runtimes, and which are in use | `undust report` | 2 | Section `simulators`, from `simctl runtime list`: name, size, last use, and how many simulators need it. Without Xcode's tools, `simulator.runtimes` shows the files |
| Simulators whose runtime is gone | `xcode.unavailable_simulators` | 2 | |
| Caches that Xcode makes for simulators | `simulator.caches` | 1 | |
| The same for all users of the Mac | `simulator.system_caches` | 2 | Shown only: belongs to root |
| Caches of apps in simulators | `simulator.app_caches` | 2 | |
| Data in each simulator | `undust report`, `simulator.app_data` | 3 | Each with its name and when it was last started |
| Booted simulators | `undust report`, `undust mem` | - | They count as in use, and so does their runtime |

## 8. Updaters

| Requirement | Undust | Tier | Note |
|---|---|---|---|
| Installed and newest version of each app | `undust updates` | - | The report compares only with what was downloaded |
| Downloads of updates that are installed by now | `undust report` | 2 | Section `updaters`. The version in the download against the installed one. Only shown |
| Updates that are about to be installed stay | `undust report` | 4 | Sparkle, Squirrel (`ShipIt`), Electron's, Google's and Microsoft's updaters. One whose version is not clear stays too |

## 9. Startup items

| Requirement | Undust | Tier | Note |
|---|---|---|---|
| Login items, launch agents and daemons of the user and the system | `undust report`, `undust audit` | - | Section `startup` says whether launchd has it loaded, and that not loaded is not the same as not needed. `undust audit` says who signed it, and has the login items |
| Removing a definition is something else than uninstalling | partly `undust report`, `undust uninstall` | - | The report says so. `undust uninstall --orphans` removes launch agents whose program is gone. Missing: turning one off that still works |

## 10. App leftovers

| Requirement | Undust | Tier | Note |
|---|---|---|---|
| Files of apps that are gone | `undust report`, `undust uninstall` | - | Section `leftovers` also looks at command line tools and running programs. Data that may be the only copy is tier 3 |
| Data of old versions that may be the only copy | `jetbrains.old_versions` | 3 | Review only |

## 11. In use

| Requirement | Undust | Tier | Note |
|---|---|---|---|
| Open files and running programs before anything moves | `undust clean` | - | Checked again right before each move. Not knowing counts as in use |
| Who uses it: program, parent, working folder, ports | `undust report`, `undust mem` | - | Section `activity`, for everything the report lists that somebody uses. Never the arguments of a program |

## 12. Personal media and cloud

| Requirement | Undust | Tier | Note |
|---|---|---|---|
| Photos, Photo Booth and other libraries, each by its name | `undust report` | 3 | Section `media`. Only measured as a whole |
| Folders of cloud services, with the warning that deleting syncs | `undust report` | 4 | With the number of files that are only online |
| The user's own large and duplicate files | `undust large`, `undust dupes` | 3 | One by one, picked by the user |
| Backups of iPhones and iPads | `undust report`, `ios.device_backups` | 3 | |
| Attachments in Mail and Messages | `undust report`, `undust kept` | 3 | Only their sizes, with the way to delete them in the app |
| Projects, databases and keys stay | `undust report` | 4 | Databases of Homebrew's servers, Postgres.app, DBngin and Herd, and the folders with keys. Of projects, only build outputs are looked at |

## 13. Agent tools

| Requirement | Undust | Tier | Note |
|---|---|---|---|
| Chats of Claude, Codex, Cursor and others | `claude_code.chats`, `codex.sessions`, `cursor_agent.chats`, `gemini.chats`, `antigravity.chats`, `copilot.sessions`, `opencode.sessions` | 3 | Often several GB, and nowhere else |
| Their databases | `agents.databases` | 4 | Never one with a `-wal` or `-shm` file: it is open |
| Their caches and logs | `claude_code.cache`, `claude_desktop.web_cache`, `codex.logs`, `cursor_agent.logs`, `copilot.logs`, `antigravity.cache`, `qoder.cache`, `opencode.cache`, `chrome_devtools_mcp.cache`, `t3code.cache`, `t3code.logs` | 1 | `t3code.server_cache` and `conductor.cache` are tier 2 |
| Work trees of Codex, Cursor and T3 Code | `agents.worktrees`, `t3code.worktrees` | 2 | One item for each work tree. Moved only when git says that all work in it is committed and pushed, see DECISIONS.md |
| What they made for the user | `undust report`, `conductor.workspaces`, `conductor.archived_contexts`, `t3code.chats`, `claude_desktop.work`, `claude_code.chats` | 3 | Section `agents` adds the work trees in `.claude/worktrees` of projects. One item for each work tree, with its size |
| Their sign-ins | `agents.credentials` | 4 | With their settings, which can contain keys |
| Plugins and packages they run from | `agents.plugins` | 4 | Also the complete ones in `~/.cache/codex-runtimes` |
| Old versions of their programs | `undust report`, `claude_code.versions`, `cursor_agent.versions`, `copilot.versions` | 2 | The newest of each folder and the one a link in `~/.local/bin` leads to are tier 4 in the report, as `undust scan` keeps them. Only shown |
| Downloaded AI models | `huggingface.hub`, `lm_studio.models`, `ollama.models`, `undust models` | 3 | One by one |

## 14. Output

| Requirement | Undust | Tier | Note |
|---|---|---|---|
| Free space and the most important finding first | `undust report` | - | |
| A table by tier, the largest first | `undust report`, `undust scan` | - | `undust scan` groups by category within a tier |
| Estimates are marked | `undust report`, `undust scan` | - | "≥", "≤" and "~", and `estimate` in the JSON report |
| Say that nothing was changed | `undust report`, `undust scan` | - | The last line |

## Only in Undust

Rules for things that are in neither list.

| Only in Undust | Undust | Tier | Note |
|---|---|---|---|
| Caches of the T3 Code app | `t3code.cache` | 1 | |
| What the T3 Code server keeps to be faster: the agents' status and ready copies of projects | `t3code.server_cache` | 2 | |
| Logs of the T3 Code server | `t3code.logs` | 1 | After 7 days |
| Work trees of T3 Code | `t3code.worktrees` | 2 | Moved only when git says that all work in it is committed and pushed |
| Workspaces of Conductor | `conductor.workspaces` | 3 | They may hold changes and notes that are nowhere else |
| What T3 Code's threads were given | `t3code.chats` | 3 | |
| Notes of archived Conductor workspaces | `conductor.archived_contexts` | 3 | Git never records them |
| Caches of Conductor | `conductor.cache` | 2 | |
| What the GitHub CLI downloaded | `gh.cache` | 1 | Run logs and answers of the API, in `~/.cache/gh` on macOS too |
| Old logs in the folders of apps in Application Support | `app_support.old_logs` | 1 | After 30 days, only files named like logs |
| What the user typed in zsh | `privacy.zsh_history` | 3 | `undust privacy` moves it to the Trash if the user asks |
| What the user typed in bash | `privacy.bash_history` | 3 | The same |
| What the user typed in fish | `privacy.fish_history` | 3 | The same |
| Music that was downloaded in Spotify | `spotify.offline_music` | 3 | Spotify removes it itself |
| Virtual machines of Parallels, VMware Fusion, VirtualBox and UTM | `virtual_machines.disks` | 4 | Next to caches that rules clean |
| Folders of cloud services with an account or company in their name | `cloud.synced_folders` | 4 | Deleting there deletes everywhere. The path guard refuses the usual names |
| What Box, Dropbox, Google Drive and OneDrive know about the files, and what is not uploaded yet | `cloud.sync_data` | 4 | |
| Automatically saved copies of Office, WPS Office, Photoshop and InDesign | `documents.recovery` | 4 | After a crash they may be the only copy |
| Downloads of CocoaPods and Carthage | `cocoapods.cache`, `carthage.cache` | 1 | In Mole only a comment |
| CocoaPods' list of all public pods | `cocoapods.specs` | 2 | `master` is a git repository of several GB |
| What the Dart analysis server remembers | `dart.analysis_cache` | 1 | |
| Android emulators | `android.emulators` | 3 | With the apps and data in them |
| Installers that nvm downloaded | `nvm.cache` | 1 | The versions are in `node.versions` |
| What NuGet downloaded to look for packages | `nuget.http_cache` | 1 | |
| Versions of Bazel that Bazelisk downloaded | `bazelisk.downloads` | 1 | |
| Results of earlier builds in ccache and sccache | `ccache.cache`, `sccache.cache` | 1 | |
| What macOS noted about the user's fonts | `macos.font_caches` | 3 | Only shown. `undust optimize --task fonts` clears them, and macOS then forgets which fonts were turned off |
| What programs left in `~/Library/Caches/TemporaryItems` | `user.temporary_items` | 2 | After 7 days |
