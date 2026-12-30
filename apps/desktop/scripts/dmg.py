# The window that opens from the .dmg, read by dmgbuild (package-macos.sh). It writes the layout
# itself and needs no Finder. The picture and why it looks like this: assets/macos/dmg/window.html.
files = [defines["app"]]  # noqa: F821 (dmgbuild hands it in)
symlinks = {"Applications": "/Applications"}
format = "UDZO"

# window@2x.png beside it is found by name
background = "assets/macos/dmg/window.png"
# 600 of the picture and Finder's title bar
window_rect = ((200, 120), (480, 628))
icon_size = 112
text_size = 13
# the middle of each icon: the top of the arrow's shaft, and its head
icon_locations = {"ytdlpd.app": (240, 90), "Applications": (240, 374)}
