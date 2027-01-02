"""Report the libraries actually loaded by the worker and the calibrated field."""

import json
import os
from pathlib import Path
import sysconfig

import numpy as np
import scipy
import shapely
import skimage
import threadpoolctl

from field_ops import measure


image, report = measure()
report["seed_id"] = json.loads(os.environ["COMSOLQ_PARAMS"])["seed_id"]
report["platform"] = sysconfig.get_platform()
report["versions"] = {
    "numpy": np.__version__,
    "scipy": scipy.__version__,
    "shapely": shapely.__version__,
    "scikit-image": skimage.__version__,
    "threadpoolctl": threadpoolctl.__version__,
}
report["pools"] = [
    [pool["internal_api"], pool["num_threads"]] for pool in threadpoolctl.threadpool_info()
]
np.save("calibrated.npy", image, allow_pickle=False)
Path("science.json").write_text(json.dumps(report, allow_nan=False), encoding="utf-8")
