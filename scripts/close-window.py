#!/usr/bin/env python3
"""Asks an X11 window to close, as its close button does.

Usage: close-window.py <title>

A window manager sends WM_DELETE_WINDOW for a press on the button. xdotool of
Ubuntu 22.04 cannot, and Xvfb has no window manager.
"""

import ctypes
import sys

CLIENT_MESSAGE = 33


class ClientMessage(ctypes.Structure):
    """XClientMessageEvent, as large as an XEvent."""

    _fields_ = [
        ("type", ctypes.c_int),
        ("serial", ctypes.c_ulong),
        ("send_event", ctypes.c_int),
        ("display", ctypes.c_void_p),
        ("window", ctypes.c_ulong),
        ("message_type", ctypes.c_ulong),
        ("format", ctypes.c_int),
        ("data", ctypes.c_long * 5),
        ("padding", ctypes.c_long * 12),
    ]


def windows(x11, display, parent):
    """All windows in `parent`."""
    root, above, count = ctypes.c_ulong(), ctypes.c_ulong(), ctypes.c_uint()
    children = ctypes.POINTER(ctypes.c_ulong)()
    x11.XQueryTree(
        display, ctypes.c_ulong(parent), ctypes.byref(root), ctypes.byref(above),
        ctypes.byref(children), ctypes.byref(count),
    )
    for index in range(count.value):
        yield children[index]
        yield from windows(x11, display, children[index])


def main():
    x11 = ctypes.CDLL("libX11.so.6")
    x11.XOpenDisplay.restype = ctypes.c_void_p
    x11.XInternAtom.restype = x11.XDefaultRootWindow.restype = ctypes.c_ulong
    display = ctypes.c_void_p(x11.XOpenDisplay(None))
    if not display:
        sys.exit("close-window: no display")
    for window in windows(x11, display, x11.XDefaultRootWindow(display)):
        name = ctypes.c_char_p()
        x11.XFetchName(display, ctypes.c_ulong(window), ctypes.byref(name))
        if name.value != sys.argv[1].encode():
            continue
        event = ClientMessage(type=CLIENT_MESSAGE, window=window, format=32)
        event.message_type = x11.XInternAtom(display, b"WM_PROTOCOLS", 0)
        event.data[0] = x11.XInternAtom(display, b"WM_DELETE_WINDOW", 0)
        x11.XSendEvent(display, ctypes.c_ulong(window), 0, ctypes.c_long(0), ctypes.byref(event))
        x11.XCloseDisplay(display)
        return
    sys.exit(f"close-window: no window has the title {sys.argv[1]}")


main()
