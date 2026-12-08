"""ytdlpd's YouTube warm-up at app start (engine::jsc::warm). Kept out of `yt_dlp_plugins`: yt-dlp's
plugin loader puts a module into sys.modules before running it, so a probe on another thread
can hand a half-loaded plugin module to this import."""
import re

from yt_dlp import YoutubeDL
from yt_dlp.extractor.youtube.jsc.provider import JsChallengeRequest, JsChallengeType, NChallengeInput


# a watch page links the player yt-dlp downloads for it; this video has been up since 2005
_PAGE = 'https://www.youtube.com/watch?v=jNQXAC9IVRw'


def warm(cache_dir, js_runtimes, proxy=None, asks=3):
    """Preprocesses the players YouTube serves now into the cache, through yt-dlp's own solver
    (same key, same runtime as downloads). YouTube serves more than one player at a time (one in
    about 9 of 10 pages, 2026-12-08), so a watch page is read `asks` times. Returns the player
    ids that are cached now."""
    params = {'cachedir': cache_dir, 'quiet': True, 'no_warnings': True, 'js_runtimes': js_runtimes}
    if proxy:
        params['proxy'] = proxy
    with YoutubeDL(params) as ydl:
        ids = []
        for _ in range(asks):
            body = ydl.urlopen(_PAGE).read().decode('utf-8', 'replace')
            found = re.search(r'/s/player/([0-9a-fA-F]{8})/', body)
            if found and found.group(1) not in ids:
                ids.append(found.group(1))
        if not ids:
            raise RuntimeError('the watch page names no player')
        ie = ydl.get_info_extractor('Youtube')
        ie.initialize()  # makes the challenge director
        warmed = []
        for pid in ids:
            # the variant a watch page links, rewritten the way yt-dlp rewrites it for downloads
            url = ie._construct_player_url(
                player_url=f'https://www.youtube.com/s/player/{pid}/player_ias.vflset/en_US/base.js')
            request = JsChallengeRequest(JsChallengeType.N, NChallengeInput(url, ['ytdlpdWarmUp00']))
            for response in ie._jsc_director.bulk_solve([request]):
                if getattr(response, 'error', None) is None:
                    warmed.append(pid)
        return warmed
