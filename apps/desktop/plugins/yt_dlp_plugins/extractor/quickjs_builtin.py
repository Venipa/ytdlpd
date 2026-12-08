"""ytdlpd's built-in JavaScript runtime for YouTube's challenges, used when no bun, node or deno is
installed, and a fix for yt-dlp's preprocessed player cache.

`ytdlpd_jsc` exists only inside ytdlpd (engine::jsc, QuickJS in the app), so plain yt-dlp skips this.
"""
import os
import threading
import time

from yt_dlp.extractor.youtube.jsc._builtin.ejs import EJSBaseJCP
from yt_dlp.extractor.youtube.jsc.provider import (
    JsChallengeProviderError,
    register_preference,
    register_provider,
)
from yt_dlp.version import __version__

try:
    import ytdlpd_jsc
except ImportError:
    ytdlpd_jsc = None

# Cache fix: upstream leaves the preprocessed player cache off ("files are large and we do not
# support rotation"). Without it every video preprocesses the 2-4 MB player again: deno 0.5 s,
# QuickJS 4 s; cached it is 0.13-0.26 s. Rotation is `_prune` below.
EJSBaseJCP._ENABLE_PREPROCESSED_PLAYER_CACHE = True
_FRESH_SECS = 60  # files younger than this are left alone
_KEEP_PLAYERS = 5  # YouTube serves several players at once (2 seen within a minute)


def _prune(cache_dir):
    """Keeps the newest `_KEEP_PLAYERS` cached players written by this yt-dlp version (a new
    yt-dlp brings a new solver, whose preprocessed output may differ); deletes the rest."""
    try:
        names = [n for n in os.listdir(cache_dir) if n.startswith('player')]
    except OSError:
        return
    stamp = f'"yt-dlp_version": "{__version__}"'.encode()
    current = []
    for name in names:
        path = os.path.join(cache_dir, name)
        try:
            # another worker may still be writing it (its head is empty or partial)
            if time.time() - os.path.getmtime(path) < _FRESH_SECS:
                continue
            with open(path, 'rb') as f:
                head = f.read(64)
            if stamp in head:
                current.append((os.path.getmtime(path), path))
            else:
                os.remove(path)
        except OSError:
            pass
    for _, path in sorted(current, reverse=True)[_KEEP_PLAYERS:]:
        try:
            os.remove(path)
        except OSError:
            pass


# yt-dlp imports plugin modules more than once; a provider may be registered only once
if ytdlpd_jsc is not None and not getattr(ytdlpd_jsc, 'registered', False):
    ytdlpd_jsc.registered = True
    # one solve per player at a time: a probe that comes while the warm-up preprocesses its
    # player waits, then reads the cache (0.3 s) instead of preprocessing again (5 s); probes for
    # other players do not wait. Kept on the Rust module: this file may be imported more than once
    ytdlpd_jsc.locks = {}
    ytdlpd_jsc.locks_guard = threading.Lock()

    def _player_lock(requests):
        urls = {r.input.player_url for r in requests}
        # shortcut: a bulk solve for several players locks the first one only; yt-dlp sends one
        # player per call today
        with ytdlpd_jsc.locks_guard:
            return ytdlpd_jsc.locks.setdefault(min(urls, default=''), threading.Lock())

    @register_provider
    class YtdlpdQuickJSJCP(EJSBaseJCP):
        PROVIDER_NAME = 'ytdlpd-quickjs'
        JS_RUNTIME_NAME = 'ytdlpd-quickjs'
        PROVIDER_VERSION = '1.0.0'
        BUG_REPORT_LOCATION = 'https://github.com/Venipa/ytdlp-gui/issues'

        def __init__(self, *args, **kwargs):
            super().__init__(*args, **kwargs)
            # one provider is made per YouTube extractor, so this runs once per process
            if self.ie.cache.enabled:
                _prune(os.path.join(self.ie.cache._get_root_dir(), self._CACHE_SECTION))

        def is_available(self, /) -> bool:
            # built in: no runtime to find
            return self._available

        def _real_bulk_solve(self, /, requests):
            with _player_lock(requests):
                responses = list(super()._real_bulk_solve(requests))
            yield from responses

        def _run_js_runtime(self, stdin: str, /) -> str:
            try:
                return ytdlpd_jsc.solve(stdin)
            except RuntimeError as e:
                raise JsChallengeProviderError(f'Error running built-in QuickJS: {e}') from e

    @register_preference(YtdlpdQuickJSJCP)
    def preference(provider, requests):
        # below deno 1000, node 900, bun 800, quickjs 850: an installed runtime always wins
        return 100
