"""Conservative, repeatable endpoint for paired private-window pixel samples."""
from __future__ import annotations

from PIL import ImageChops, ImageStat

from host import require


def gray(image):
    return image.reduce(3).convert("L")


def distance(left, right, mask=None):
    return ImageStat.Stat(ImageChops.difference(left, right), mask).mean[0]


class Transition:
    """Compare the changed regions, overall image and the search result separately.

    Changing only the active control's hover, blanking the list or stretching
    the old window to its new size must not count as a rendered result.
    """

    def __init__(self, before, after, result_box=None):
        self.size = after.size
        self.expected = gray(after)
        source = gray(before)
        if source.size != self.expected.size:
            source = source.resize(self.expected.size)
        self.mask = ImageChops.difference(source, self.expected).point(
            lambda pixel: 255 if pixel >= 14 else 0)
        count = self.mask.histogram()[255]
        require(count >= 25, "Insufficient changed cells in calibration")
        self.origin = distance(source, self.expected, self.mask)
        self.reference = dict(changed_cells=count, origin=round(self.origin, 5), size=list(self.size))
        self.result_box = result_box
        if result_box:
            self.result = after.crop(result_box).convert("L")
            require(ImageStat.Stat(self.result).stddev[0] > 8,
                    "Search row is blank in the reference capture")

    def compare(self, current):
        if current.size != self.size:
            return None
        observed = gray(current)
        ratio = distance(observed, self.expected, self.mask) / self.origin
        overall = distance(observed, self.expected)
        local = 0
        if self.result_box:
            local = distance(current.crop(self.result_box).convert("L"), self.result)
        return [round(x, 5) for x in (ratio, overall, local)]


def regions_match(sample):
    return sample is not None and sample[0] <= .15 and sample[2] <= .7


def matched(sample):
    return regions_match(sample) and sample[1] <= 1.5
