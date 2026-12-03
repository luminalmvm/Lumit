"""Verify that a known textured video frame is visible in a Windows test editor."""

import argparse
import threading

import cv2
import numpy as np
import win32gui
import win32process
from windows_capture import WindowsCapture


def capture_editor(pid):
    windows = []

    def find(hwnd, _):
        if (win32process.GetWindowThreadProcessId(hwnd)[1] == pid
                and win32gui.GetClassName(hwnd) == "FLUTTER_RUNNER_WIN32_WINDOW"
                and win32gui.IsWindowVisible(hwnd)):
            windows.append(hwnd)

    win32gui.EnumWindows(find, None)
    if len(windows) != 1:
        raise RuntimeError(f"Expected one visible editor window for PID {pid}")
    capture = WindowsCapture(window_hwnd=windows[0], draw_border=False, cursor_capture=False)
    finished = threading.Event()
    pixels = []

    @capture.event
    def on_frame_arrived(frame, control):
        pixels.append(frame.frame_buffer[:, :, :3].copy())
        finished.set()
        control.stop()

    @capture.event
    def on_closed():
        finished.set()

    running = capture.start_free_threaded()
    try:
        if not finished.wait(8) or not pixels:
            raise RuntimeError("The test window did not deliver a frame")
    finally:
        if not finished.is_set():
            running.stop()
        running.wait()
    return pixels[0]


def verify(reference, window, region):
    height, width = window.shape[:2]
    left, top, right, bottom = region
    viewer = window[round(top * height):round(bottom * height),
                    round(left * width):round(right * width)]
    sift = cv2.SIFT_create(nfeatures=6500)
    source_points, source = sift.detectAndCompute(reference, None)
    view_points, view = sift.detectAndCompute(cv2.cvtColor(viewer, cv2.COLOR_BGR2GRAY), None)
    if source is None or view is None or len(view) < 2:
        raise AssertionError("The reference or viewport has no identifiable detail")
    pairs = cv2.BFMatcher().knnMatch(source, view, k=2)
    matches = [a for a, b in pairs if a.distance < 0.72 * b.distance]
    if len(matches) < 12:
        raise AssertionError(f"Only {len(matches)} candidate matches in the viewport")
    points = np.float32([source_points[m.queryIdx].pt for m in matches])
    shown = np.float32([view_points[m.trainIdx].pt for m in matches])
    _, mask = cv2.estimateAffinePartial2D(points, shown, method=cv2.RANSAC,
                                          ransacReprojThreshold=3)
    if mask is None:
        raise AssertionError("No consistent frame position in the viewport")
    inliers = shown[mask.ravel() != 0]
    # A project thumbnail can also contain the right picture. Require matching
    # features throughout the viewport region, under the same image transform.
    if (len(inliers) < 12 or np.ptp(inliers[:, 0]) < viewer.shape[1] / 4
            or np.ptp(inliers[:, 1]) < viewer.shape[0] / 4):
        raise AssertionError("The reference frame does not cover the expected viewport")
    print(f"{len(inliers)} matching features across the viewport")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pid", type=int, help="PID of the isolated test editor")
    parser.add_argument("reference", help="Independently decoded PNG of the paused frame")
    parser.add_argument("--region", nargs=4, type=float, default=(0.25, 0.10, 0.77, 0.66),
                        metavar=("LEFT", "TOP", "RIGHT", "BOTTOM"),
                        help="Viewport bounds as fractions of the window")
    args = parser.parse_args()
    left, top, right, bottom = args.region
    if not (0 <= left < right <= 1 and 0 <= top < bottom <= 1):
        parser.error("Region must be a nonempty rectangle within the window")
    reference = cv2.imread(args.reference, cv2.IMREAD_GRAYSCALE)
    if reference is None:
        parser.error("Cannot read the reference image")
    verify(reference, capture_editor(args.pid), args.region)
