"""All one-, two- and three-part omissions in the five-part RAR fixture.

The supplied two REV files cover any two absent parts. A third missing part
must produce a shortage warning without publishing a partial archive.
"""
from functools import partial
from itertools import combinations

from workbench import main
from workbench_rar import explicit_directory


if __name__ == "__main__":
    cases = {"missing_" + "".join(map(str, parts)): partial(explicit_directory, missing=parts)
             for count in (1, 2, 3) for parts in combinations(range(1, 6), count)}
    raise SystemExit(main(cases))
