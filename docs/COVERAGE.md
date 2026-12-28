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
| Needs an administrator | The place belongs to root, and no cleanup asks for a password. Only `sweep optimize` runs a few commands of macOS with `sudo`. A rule with `requires_admin: true` shows it and cannot clean it |
| Planned | Somebody works on it |
| Not a cleanup | Repairs or settings. They free no space. `sweep optimize` has those that are safe, and [OPTIMIZE.md](OPTIMIZE.md) says why the others are left out |

## How to keep it up to date

- **With a new rule,** replace `gap` in its rows by the rule's id in backticks, set its tier, and write in the note only what is still worth knowing. A rule for something that is in neither list goes to [Only in Sweep](#only-in-sweep).
- **Do not add or remove rows of the first list.** They come from Mole. [`scripts/mole-targets.py`](../scripts/mole-targets.py) gets the list from its source, and `scripts/mole-targets.py --check` compares it with this file. That goes online, so CI does not do it.
- **`cargo test -p sweep-cli coverage` fails** if a rule or command does not exist, if a tier is not that of the rule, or if a rule is in no row.

Not in the first list: what is only a comment in Mole, such as the caches of CocoaPods and Flutter, its uninstaller, and the hints in `lib/clean/hints.sh`, which repeat other targets.

## App caches

From `app_caches.sh`, and the cloud, office and virtualization parts of `user.sh`. Nothing is offered while the app runs. An item with a sign-in or a local database of a web app in it (`Cookies`, `IndexedDB`, `Local Storage`) stays as a whole.

| Mole target | Sweep | Tier | Note |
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
| `~/Movies/**/*.fcpbundle/**/Render Files/High Quality Media` | gap | 4 | Blocked: `~/Movies`. Final Cut Pro does it itself: File > Delete Generated Library Files |
| `~/Movies/**/*.fcpbundle/**/Transcoded Media/Proxy Media` | gap | 4 | Blocked: `~/Movies`. Final Cut Pro does it itself: File > Delete Generated Library Files |
| `~/Library/Caches/net.telestream.screenflow10/*` | `screenflow.cache` | 1 | |
| `~/Library/Caches/com.apple.FinalCut/*` | `final_cut.cache` | 1 | |
| `~/Library/Caches/com.blackmagic-design.DaVinciResolve/*` | `davinci_resolve.cache` | 1 | |
| `~/Movies/CacheClip/*` | gap | 4 | Blocked: `~/Movies`. DaVinci Resolve does it itself: Playback > Delete Render Cache |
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
| `~/.lesshst` | `privacy.less_history` | 3 | What the user searched for in `less`. Shown, never cleaned. `sweep privacy` does not list it yet |
| `~/.viminfo.tmp` | `vim.crash_leftovers` | 2 | Left when Vim crashed, a few kB |
| `~/.wget-hsts` | `privacy.wget_hosts` | 3 | Which sites need encryption, and with it which were visited. Shown, never cleaned. `sweep privacy` does not list it yet |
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

| Mole target | Sweep | Tier | Note |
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
| `docker system prune --filter until=720h` | partly `docker.build_cache` | 2 | Mole only names the command. Missing: a list of images, containers and volumes. Never run `system prune`, it removes stopped containers |
| `~/Library/Group Containers/*dev.orbstack/data` | `containers.vm_disks` | 4 | Images, containers and volumes |
| `nix-collect-garbage --delete-older-than 30d` | partly `nix.store` | 2 | Shown only, with the command. Needs the engine: only Nix can tell how much it would free |
| `~/.kube/cache/*` | gap | 4 | Blocked: `~/.kube` |
| `~/.local/share/containers/storage/tmp/*` | `podman.temporary` | 2 | |
| `~/.aws/cli/cache/*` | gap | 4 | Blocked: `~/.aws`. AWS CLI cache |
| `~/.config/gcloud/logs/*` | gap | 4 | Blocked: `~/.config/gcloud`. Google Cloud logs |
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
| `~/.gradle/caches/build-cache-*/*` | `gradle.caches` | 2 | Sweep offers all of `~/.gradle/caches` |
| `~/.gradle/notifications/*` | `gradle.temporary` | 1 | |
| `~/.gradle/daemon/*` | `gradle.daemon_logs` | 1 | |
| `~/.gradle/workers/*` | `gradle.temporary` | 1 | |
| `~/Library/Application Support/JetBrains/Toolbox/apps/*/ch-*/<version>` | partly `jetbrains.toolbox_versions` | 2 | Shown only. Needs the engine: keep the one in use and the newest other one, which is the way back |
| `~/Library/Logs/JetBrains/*` | `jetbrains.logs`, `user.old_logs` | 1 | Logs of each IDE version. Others, such as Toolbox, after 30 days |
| `~/Library/Application Support/Claude/claude-code/<version>` | partly `claude_code.versions` | 2 | Shown only. Needs the engine: keep the one in use and the newest other one, which is the way back |
| `~/Library/Application Support/Claude/claude-code-vm/<version>` | partly `claude_code.versions` | 2 | Shown only. Needs the engine: keep the one in use and the newest other one, which is the way back |
| `~/.local/share/claude/versions/<version>` | partly `claude_code.versions` | 2 | Shown only. Needs the engine: keep the one in use and the newest other one, which is the way back |
| `~/.local/share/cursor-agent/versions/<version>` | partly `cursor_agent.versions` | 2 | Shown only. Needs the engine: keep the one in use and the newest other one, which is the way back |
| `~/.copilot/pkg/universal/<version>` | partly `copilot.versions` | 2 | Shown only. Needs the engine: keep the one in use and the newest other one, which is the way back |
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
| `<project>/.claude/worktrees/*` | partly `sweep purge` | 3 | Build artifacts in them. Missing: the work trees themselves, which may hold work that is nowhere else. Needs the engine: `git status` and unpushed commits. A rule would keep `sweep purge` out |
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
| `/opt/homebrew/var/homebrew/locks/*` | gap | 4 | Left out on purpose. Empty files, and removing one while `brew` runs breaks it. A rule would list them on every Mac for good |
| `/usr/local/var/homebrew/locks/*` | gap | 4 | Left out on purpose. Empty files, and removing one while `brew` runs breaks it. A rule would list them on every Mac for good |
| `brew cleanup --prune=30` | `homebrew.cache` | 1 | Sweep uses `--prune=all` |
| `brew autoremove` | gap | 2 | Not a cleanup: it uninstalls programs. Left out on purpose. Could be shown with `--dry-run` |
| `~/.m2/repository/*` | `maven.repository` | 3 | Shown only: `mvn install` puts your own packages here, and those may be the only copy. Mole skips it by default |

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

From `purge_shared.sh`, `project.sh`, `caches.sh` and `bin/purge.sh`: build artifacts in the user's projects. Mole looks in `~/www`, `~/dev`, `~/Projects`, `~/GitHub`, `~/Code`, `~/Workspace`, `~/Repos`, `~/Development` and `~/Library/CloudStorage`, and in folders with a project file in the home folder. Sweep looks in the folders that `sweep purge --help` names and in those the user adds. It mentions other folders that seem to hold projects.

| Mole target | Sweep | Tier | Note |
|---|---|---|---|
| `<project>/**/.next/cache/*` | partly `sweep purge` | 2 | Only together with all of `.next`, so not while the project is in use |
| `<project>/**/__pycache__` | `sweep purge` | 2 | Not inside of a virtual environment |
| `<project>/**/.dart_tool` | `sweep purge` | 2 | Next to a `pubspec.yaml` |
| `<project>/**/build` | `sweep purge` | 2 | Only next to a project file. Some projects keep their own scripts in a folder of this name |
| `<project>/**/node_modules` | `sweep purge` | 2 | Next to a `package.json` |
| `<project>/**/target` | partly `sweep purge` | 2 | Next to a `Cargo.toml`. Missing: next to a `pom.xml` |
| `<project>/**/dist` | `sweep purge` | 2 | Only next to a project file. May be under version control |
| `<project>/**/venv` | `sweep purge` | 2 | Only with a `pyvenv.cfg` in it |
| `<project>/**/.venv` | `sweep purge` | 2 | Only with a `pyvenv.cfg` in it |
| `<project>/**/.pytest_cache` | `sweep purge` | 2 | |
| `<project>/**/.mypy_cache` | `sweep purge` | 2 | |
| `<project>/**/.tox` | `sweep purge` | 2 | |
| `<project>/**/.nox` | `sweep purge` | 2 | |
| `<project>/**/.ruff_cache` | `sweep purge` | 2 | |
| `<project>/**/.gradle` | `sweep purge` | 2 | Of a project, never `~/.gradle` |
| `<project>/**/.next` | `sweep purge` | 2 | |
| `<project>/**/.nuxt` | `sweep purge` | 2 | |
| `<project>/**/.output` | `sweep purge` | 2 | Only next to a `package.json` |
| `<project>/**/vendor` | `sweep purge` | 2 | Only next to a `composer.json`. Go and Rails projects keep it under version control |
| `<project>/**/bin` | `sweep purge` | 2 | Only next to a .NET project file, and with `Debug` or `Release` in it |
| `<project>/**/obj` | `sweep purge` | 2 | Only next to a .NET project file |
| `<project>/**/.turbo` | `sweep purge` | 2 | |
| `<project>/**/.parcel-cache` | `sweep purge` | 2 | |
| `<project>/**/.zig-cache` | `sweep purge` | 2 | |
| `<project>/**/zig-out` | `sweep purge` | 2 | Next to a `build.zig` |
| `<project>/**/.angular` | `sweep purge` | 2 | |
| `<project>/**/.svelte-kit` | `sweep purge` | 2 | |
| `<project>/**/.astro` | `sweep purge` | 2 | |
| `<project>/**/coverage` | `sweep purge` | 2 | Only next to a project file. May be source code |
| `<project>/**/DerivedData` | `sweep purge` | 2 | Of a project, never the one of Xcode |
| `<project>/**/Pods` | `sweep purge` | 2 | Next to a `Podfile`. May be under version control |
| `<project>/**/.cxx` | `sweep purge` | 2 | Next to a `build.gradle` |
| `<project>/**/.expo` | `sweep purge` | 2 | Of a project, never `~/.expo` |
| `<project>/**/.build` | `sweep purge` | 2 | Next to a `Package.swift` |
| `<project>/**/<folder with CACHEDIR.TAG>` | `sweep purge` | 3 | Only shown. People also use this file to keep a folder out of their backups |

## Installers

From `bin/installer.sh`: disk images, packages and archives, two levels deep. A zip counts only with an app or installer in it. `sweep installers` does the same in `~/Downloads` and `~/Desktop`.

| Mole target | Sweep | Tier | Note |
|---|---|---|---|
| `~/Downloads/**/*.{dmg,pkg,mpkg,iso,xip,zip}` | `sweep installers` | 2 | Tier 1 if this Mac has what is in it. Also `.ipsw` and unfinished downloads, which stay. Not while an image is mounted |
| `~/Desktop/**/*.{dmg,pkg,mpkg,iso,xip,zip}` | `sweep installers` | 2 | The same. Single files go through the guard for picked files, as in `sweep large` |
| `~/Documents/**/*.{dmg,pkg,mpkg,iso,xip,zip}` | partly `sweep installers` | 2 | Only files right in `~/Documents`. Missing on purpose: folders in it, which are somebody's work |
| `~/Public/**/*.{dmg,pkg,mpkg,iso,xip,zip}` | gap | 2 | Left out on purpose: others in the network may use it. `sweep large` with `--pick` moves single files |
| `~/Library/Downloads/**/*.{dmg,pkg,mpkg,iso,xip,zip}` | gap | 2 | Hardly any program uses it. The guard for picked files refuses all of `~/Library` |
| `/Users/Shared/**/*.{dmg,pkg,mpkg,iso,xip,zip}` | gap | 3 | Blocked: folders outside of the home folder that belong to users. Others may need the file, so only show it |
| `/Users/Shared/Downloads/**/*.{dmg,pkg,mpkg,iso,xip,zip}` | gap | 3 | Blocked: folders outside of the home folder that belong to users. Others may need the file, so only show it |
| `~/Library/Caches/Homebrew/**/*.{dmg,pkg,mpkg,iso,xip,zip}` | `homebrew.cache` | 1 | `brew cleanup` empties the folder |
| `~/Library/Mobile Documents/com~apple~CloudDocs/Downloads/**/*.{dmg,pkg,mpkg,iso,xip,zip}` | gap | 4 | Blocked: `~/Library/Mobile Documents`. iCloud would remove the file from other devices too |
| `~/Library/Containers/com.apple.mail/Data/Library/Mail Downloads/**/*.{dmg,pkg,mpkg,iso,xip,zip}` | `sweep installers` | 4 | Only shown. The path guard refuses `~/Library/Containers/com.apple.mail`. The same for the old place, `~/Library/Mail Downloads` |
| `~/Library/Application Support/Telegram Desktop/**/*.{dmg,pkg,mpkg,iso,xip,zip}` | gap | 2 | Received files, so only installers. The guard for picked files refuses all of `~/Library` |
| `~/Downloads/Telegram Desktop/**/*.{dmg,pkg,mpkg,iso,xip,zip}` | `sweep installers` | 2 | Received files, so only installers |

## Optimize

From `lib/optimize/tasks.sh`, `lib/optimize/maintenance.sh` and `bin/optimize.sh`. Most of it repairs something and frees no space.

| Mole target | Sweep | Tier | Note |
|---|---|---|---|
| `dscacheutil -flushcache` | `sweep optimize` | 2 | Task `dns`. Frees nothing, and needs an administrator |
| `killall -HUP mDNSResponder` | `sweep optimize` | 2 | Second half of the task `dns` |
| `qlmanage -r cache` | `sweep optimize`, `sweep privacy` | 2 | Task `quick-look`. `sweep privacy` shows the size |
| `~/Library/Caches/com.apple.iconservices.store` | gap | 1 | Icon cache. Built again at once |
| `~/Library/Caches/com.apple.iconservices` | gap | 1 | Icon cache. Built again at once |
| `~/Library/Saved Application State/**/*.savedState` | gap | 2 | Windows that apps open again, after 30 days. See `~/Library/Saved Application State/*` |
| `~/Library/Preferences/com.apple.LaunchServices.QuarantineEventsV2` | `privacy.download_history` | 3 | `sweep privacy` moves the file to the Trash if the user asks. Mole empties it |
| `~/Library/Mail/V*/MailData/Envelope Index*` | gap | 4 | Blocked: `~/Library/Mail`. A live database, which Mole makes smaller with `VACUUM` |
| `~/Library/Messages/chat.db` | gap | 4 | Blocked: `~/Library/Messages`. A live database, which Mole makes smaller with `VACUUM` |
| `~/Library/Safari/History.db` | gap | 4 | Blocked: `~/Library/Safari`. A live database, which Mole makes smaller with `VACUUM` |
| `~/Library/Safari/TopSites.db` | gap | 4 | Blocked: `~/Library/Safari`. A live database, which Mole makes smaller with `VACUUM` |
| `lsregister -gc` | `sweep optimize` | 2 | Task `launch-services`. Repairs "Open with", and frees nothing |
| `lsregister -r -f -domain local -domain user -domain system` | `sweep optimize` | 2 | Second half of the task `launch-services`. Takes minutes |
| `purge` | partly `sweep mem` | 2 | `sweep mem free` ends idle processes. Missing: `purge` itself, which needs an administrator |
| `route -n flush` | gap | 4 | Not a cleanup, and frees nothing. Can cut connections. Needs an administrator |
| `arp -a -d` | gap | 4 | Not a cleanup, and frees nothing. Can cut connections. Needs an administrator |
| `diskutil resetUserPermissions / <user>` | gap | 4 | Not a cleanup, and frees nothing. Changes permissions in the whole home folder. Needs an administrator |
| `mdutil -E /` | `sweep optimize` | 2 | Task `spotlight`, only if the user names it. Builds the search index again, which takes hours. Needs an administrator |
| `defaults write com.apple.spotlight EnabledPreferenceRules` | gap | 4 | Not a cleanup, and frees nothing. Changes settings |
| `killall Dock` | gap | 2 | Not a cleanup, and frees nothing. Restarts the Dock |
| `defaults write com.apple.desktopservices DSDontWrite{Network,USB}Stores` | gap | 4 | Not a cleanup, and frees nothing. Changes settings |
| `~/Library/LaunchAgents/*.plist (program is gone)` | `sweep uninstall` | 2 | With `--orphans`. `sweep audit` shows it too |
| `periodic daily weekly monthly` | `sweep optimize` | 2 | Task `periodic`. macOS 26 does not have it any more. Needs an administrator |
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
| Stores of other tools that fill again by themselves | `uv.cache`, `bun.cache`, `corepack.cache`, `mise.cache`, `conda.downloads`, `poetry.cache`, `composer.cache`, `scala.downloads`, `swiftpm.cache`, `cocoapods.cache`, `ruby.downloads` | 1 | uv empties its own, the others go to the Trash. More rows are in Developer |
| Stores that projects use directly: Go modules, NuGet, Yarn 2 and later, Dart | `go.module_cache`, `nuget.packages`, `yarn.berry_cache`, `dart.packages` | 2 | Projects need an install or restore afterwards |
| Stores with packages of the user | `maven.repository` | 3 | Review only |
| Versions of languages and tools, apart from the stores | `rustup.toolchains`, `node.versions`, `python.versions`, `ruby.versions`, `java.versions`, `mise.tools`, `conda.environments`, `python.environments` | 3 | Review only, because a project may need one that nothing else does. The one in use stays because all stay |
| Versions that are downloaded again when a project asks for them | `gradle.wrapper_dists`, `android.sdk` | 2 | The Android SDK is only shown: its own manager removes parts of it |
| Installed packages in projects, apart from the stores | `sweep purge` | 2 | |

## 5. Build outputs

| Requirement | Sweep | Tier | Note |
|---|---|---|---|
| Results of builds in Xcode | `xcode.derived_data` | 1 | |
| Search indexes of JetBrains IDEs | `jetbrains.caches` | 1 | |
| Build folders in projects | `sweep purge` | 2 | |
| Release archives and debug symbols stay | `xcode.archives` | 3 | Review only |
| Debug symbols of connected devices | `xcode.device_support` | 2 | Of versions that did not change for 90 days |

## 6. Docker

| Requirement | Sweep | Tier | Note |
|---|---|---|---|
| Build cache | `docker.build_cache` | 2 | `docker builder prune` |
| Images, containers and volumes, each with its size | gap | 3 | `docker system df` as a question in `tool.rs`. An unused volume may hold a database. Never `docker system prune` |
| The virtual disk stays | `docker.vm_disk` | 4 | Shown with its size |
| Caches and logs of the app itself | `docker.desktop_cache`, `docker.desktop_logs` | 1 | |
| The disks of OrbStack, Colima, Lima and Podman stay | `containers.vm_disks` | 4 | Like `docker.vm_disk` |

## 7. Simulators

| Requirement | Sweep | Tier | Note |
|---|---|---|---|
| Downloaded runtimes, and which are in use | partly `simulator.runtimes` | 2 | Each with its size, if it is not in use. Missing: `simctl runtime list -j` as a question in `tool.rs`, for names and last use. Ask which versions the user tests on |
| Simulators whose runtime is gone | `xcode.unavailable_simulators` | 2 | |
| Caches that Xcode makes for simulators | `simulator.caches` | 1 | |
| The same for all users of the Mac | `simulator.system_caches` | 2 | Shown only: belongs to root |
| Caches of apps in simulators | `simulator.app_caches` | 2 | |
| Data in each simulator | partly `simulator.app_data` | 3 | What apps saved, and photos. Missing: the name of the device, and when it was last used |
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
| Who uses it: program, parent, working folder, ports | partly `sweep scan`, `sweep mem` | - | `sweep scan` names the program that has something open in an item, `sweep mem` has all of it for development servers. Missing: parent, working folder and ports for an item |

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
| Chats of Claude, Codex, Cursor and others | `claude_code.chats`, `codex.sessions`, `cursor_agent.chats`, `gemini.chats`, `antigravity.chats`, `copilot.sessions`, `opencode.sessions` | 3 | Often several GB, and nowhere else |
| Their databases | `agents.databases` | 4 | Never one with a `-wal` or `-shm` file: it is open |
| Their caches and logs | `claude_code.cache`, `claude_desktop.web_cache`, `codex.logs`, `cursor_agent.logs`, `copilot.logs`, `antigravity.cache`, `qoder.cache`, `opencode.cache`, `chrome_devtools_mcp.cache` | 1 | |
| What they made for the user | partly `agents.worktrees`, `claude_desktop.work`, `claude_code.chats` | 3 | Work trees outside of projects, files that are not sent yet, and pasted images. Missing: `.claude/worktrees` in projects |
| Their sign-ins | `agents.credentials` | 4 | With their settings, which can contain keys |
| Plugins and packages they run from | `agents.plugins` | 4 | Also the complete ones in `~/.cache/codex-runtimes` |
| Old versions of their programs | partly `claude_code.versions`, `cursor_agent.versions`, `copilot.versions` | 2 | Shown only. Needs the engine: keep the one in use and the newest other one, which is the way back |
| Downloaded AI models | `huggingface.hub`, `lm_studio.models`, `ollama.models`, `sweep models` | 3 | One by one |

## 14. Output

| Requirement | Sweep | Tier | Note |
|---|---|---|---|
| Free space and the most important finding first | gap | - | At the top of `sweep scan` |
| A table by tier, the largest first | `sweep scan` | - | Within a tier it groups by category. Large folders that no rule knows come after them, with the app they seem to belong to |
| Estimates are marked | `sweep scan` | - | "≥" if something could not be read, "≤" if the action may free less |
| Say that nothing was changed | `sweep scan` | - | The last line |

## Only in Sweep

Rules for things that are in neither list.

| Only in Sweep | Sweep | Tier | Note |
|---|---|---|---|
| What the user typed in zsh | `privacy.zsh_history` | 3 | `sweep privacy` moves it to the Trash if the user asks |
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
