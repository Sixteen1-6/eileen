# The desktop server runs on Linux

`wp10/amend-desktop-server-linux`, 2026-12-28. Section 3.1 already lets `eileen-desktop` take
`eileen-desktop-linux` on Linux; now it does, and `eileen-desktop call desktop_windows` lists the
windows of a Linux desktop. What the desktop does not tell or allow is refused with its reason.

- The introduction and section 2.6 say that the ten tools of D112 run on Linux through
  `eileen-desktop-linux`, where the desktop allows them. D112's order, macOS and then Windows, is
  unchanged.
- Section 3.1: `eileen-desktop-linux` serves `WindowControl` too, and section 3.4's comment on that
  trait names it.
- Section 4.6: the Linux desktop lane runs when `eileen-desktop` changes, and has zenity.
- Section 6.7, acceptance 14: what the tools do on Linux is checked under WP10.

Contract change: the description of `WindowInfo::frame_rect` alone. All zeros there mean that the
system does not say where the window is.

This is WP10's choice, merged under the owner's word of 2026-12-20 that an amendment may merge once
its checks pass; not an owner decision, and open to the owner's word.
