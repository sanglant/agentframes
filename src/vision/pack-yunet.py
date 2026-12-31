"""Writes the numbers of YuNet (yunet_2023mar.onnx) as plain f32 in the order in which face.rs reads them.

Usage: python -I src/vision/pack-yunet.py yunet.onnx src/vision/yunet.bin, with numpy and onnx installed

Every step has for each block of 16 results: 16 biases and 16 numbers for each input, then (all steps but the first) 16 biases and
16 numbers for each of the 9 points of the convolution inside a channel. The four heads of a stride become one step with 16 results.
"""

import hashlib
import sys

import numpy as np
import onnx
from onnx import numpy_helper

SUM = "8f2383e4dd3cfbb4553ea8718107fc0423210dc964f9f4280604804ed2552fa4"
SIZE = 3319 * 16 * 4

source, target = sys.argv[1:]
data = open(source, "rb").read()
assert hashlib.sha256(data).hexdigest() == SUM, "this is not the known file"
graph = onnx.load_from_string(data).graph
numbers = {i.name: numpy_helper.to_array(i).astype(np.float32) for i in graph.initializer}
convolutions = [n for n in graph.node if n.op_type == "Conv"]
weights = [(numbers[n.input[1]], numbers[n.input[2]]) for n in convolutions]
assert len(weights) == 53

out = []


def write(weight, bias):
    """`weight` is [results, inputs]."""
    for at in range(0, len(bias), 16):
        out.append(bias[at : at + 16])
        out.extend(weight[at : at + 16].T)


def step(point, inside):
    (w1, b1), (w3, b3) = point, inside
    assert w1.shape[2:] == (1, 1) and w3.shape[1:] == (1, 3, 3) and len(b1) == len(b3) and len(b1) % 16 == 0
    write(w1[:, :, 0, 0], b1)
    write(w3[:, 0].reshape(len(b3), 9), b3)


first, bias = weights[0]
assert first.shape == (16, 3, 3, 3)
write(first.transpose(0, 2, 3, 1).reshape(16, 27), bias)

names = [n.input[1] for n in convolutions]
body = [i for i in range(1, 53) if "multi_level" not in names[i] and "multi_level" not in names[i - 1]]
assert body == list(range(1, 29))
for i in range(1, 23, 2):
    step(weights[i], weights[i + 1])

for i, stride in ((23, 2), (25, 1), (27, 0)):
    step(weights[i], weights[i + 1])
    pair = []
    for part in (0, 1):
        found = [
            next(i for i, n in enumerate(names) if n.endswith(f"multi_level_{kind}.{stride}.conv{part + 1}.weight"))
            for kind in ("cls", "obj", "bbox", "kps")
        ]
        pair.append(tuple(np.concatenate([weights[i][k] for i in found]) for k in (0, 1)))
    step(*pair)

packed = np.concatenate(out).astype("<f4").tobytes()
assert len(packed) == SIZE and np.isfinite(np.concatenate(out)).all()
open(target, "wb").write(packed)
print(len(packed), "bytes, sha256", hashlib.sha256(packed).hexdigest())
