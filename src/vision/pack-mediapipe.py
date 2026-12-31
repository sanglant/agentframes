"""Writes the numbers of two networks of Google's MediaPipe as plain 16-bit floats in the order in which matte.rs reads them.

The originals and their checksums, both as Google states them (Apache 2.0, see LICENSE-MediaPipe):
selfie_segmenter.tflite from https://storage.googleapis.com/mediapipe-models/image_segmenter/selfie_segmenter/float16/latest/
    stated in examples/image_segmentation/ios/RunScripts/download_models.sh of github.com/google-ai-edge/mediapipe-samples
magic_touch.tflite from https://storage.googleapis.com/mediapipe-models/interactive_segmenter/magic_touch/float32/1/
    stated in third_party/external_files.bzl of github.com/google-ai-edge/mediapipe, tag v1.0.0

Usage: python -I pack-mediapipe.py selfie_segmenter.tflite src/selfie.bin
       python -I pack-mediapipe.py magic_touch.tflite src/touch.bin, with numpy installed

A convolution is written in groups of 16 results (the last group may be smaller): their biases, then their numbers for each input. A
convolution inside the channels has the points of its square as inputs, the first one of the picture the colours of 3 x 3 points.
Nothing is rounded: the originals have 16 bits too. The file is only read, by the few lines of `Table` below.
"""

import hashlib
import struct
import sys

import numpy as np

SUMS = {
    "191ac9529ae506ee0beefa6b2c945a172dab9d07d1e802a290a4e4038226658b": ("selfie", 106404),
    "e24338a717c1b7ad8d159666677ef400babb7f33b8ad60c4d96db4ecf694cd25": ("touch", 3085321),
}
CONV, INSIDE, RESIZE, JOIN, CUSTOM = 3, 4, 23, 2, 32


class Table:
    """A table of a flatbuffer: fields that are found through a list of places."""

    def __init__(self, data, at):
        self.data, self.at = data, at
        self.places = at - struct.unpack_from("<i", data, at)[0]

    def place(self, field):
        size = struct.unpack_from("<H", self.data, self.places)[0]
        far = struct.unpack_from("<H", self.data, self.places + 4 + 2 * field)[0] if 4 + 2 * field < size else 0
        return self.at + far if far else None

    def number(self, field, kind):
        place = self.place(field)
        return struct.unpack_from(kind, self.data, place)[0] if place else 0

    def follow(self, place):
        return place + struct.unpack_from("<I", self.data, place)[0]

    def line(self, field, kind):
        place = self.place(field)
        if not place:
            return np.zeros(0, kind)
        start = self.follow(place)
        return np.frombuffer(self.data, kind, struct.unpack_from("<I", self.data, start)[0], start + 4)

    def tables(self, field):
        start = self.follow(self.place(field))
        many = struct.unpack_from("<I", self.data, start)[0]
        return [Table(self.data, self.follow(start + 4 + 4 * i)) for i in range(many)]


source, target = sys.argv[1:]
data = open(source, "rb").read()
name, many = SUMS.get(hashlib.sha256(data).hexdigest(), (None, 0))
assert name, "this is not a known file"

model = Table(data, struct.unpack_from("<I", data, 0)[0])
kinds = [max(code.number(0, "<b"), code.number(3, "<i")) for code in model.tables(1)]
buffers = model.tables(4)
graph = model.tables(2)[0]
tensors = graph.tables(0)
steps = [(kinds[s.number(0, "<I")], s.line(1, "<i4"), s.line(2, "<i4")) for s in graph.tables(3)]
# Every number is stored with 16 bits and then widened by a step of its own (6).
stored = {int(o[0]): int(i[0]) for kind, i, o in steps if kind == 6}
made = {int(o[0]): (kind, [int(x) for x in i]) for kind, i, o in steps}


def numbers(tensor):
    tensor = tensors[stored.get(int(tensor), int(tensor))]
    assert tensor.number(1, "<b") == 1, "not 16-bit floats"
    values = buffers[tensor.number(2, "<I")].line(0, "u1").tobytes()
    return np.frombuffer(values, "<f2").reshape(tensor.line(0, "<i4"))


out = []


def write(weight, bias):
    """`weight` is [results, inputs]."""
    assert weight.shape[0] == len(bias)
    for at in range(0, len(bias), 16):
        out.append(bias[at : at + 16])
        out.append(weight[at : at + 16].T.reshape(-1))


for kind, inputs, _ in steps:
    if kind == CONV:
        weight, bias = numbers(inputs[1]), numbers(inputs[2])
        weight = weight.reshape(len(bias), -1)
        before = made.get(int(inputs[0]), (None, []))
        if before[0] == JOIN:
            # Two maps lie beside each other, and the second one was enlarged. matte.rs works on them one after the other.
            kept = int(tensors[before[1][0]].line(0, "<i4")[3])
            assert made[before[1][1]][0] == RESIZE
            write(weight[:, :kept], bias)
            write(weight[:, kept:], np.zeros_like(bias))
        else:
            write(weight, bias)
    elif kind == INSIDE:
        weight, bias = numbers(inputs[1]), numbers(inputs[2])
        write(weight.reshape(-1, len(bias)).T, bias)
    elif kind == CUSTOM:
        # Every point becomes 2 x 2 points: the same as four results.
        weight, bias = numbers(inputs[1]), numbers(inputs[2])
        assert weight.shape == (1, 2, 2, 16)
        write(weight.reshape(4, 16), np.repeat(bias, 4))

packed = np.concatenate(out).astype("<f2")
assert len(packed) == many and np.isfinite(packed).all()
open(target, "wb").write(packed.tobytes())
print(name, 2 * len(packed), "bytes, sha256", hashlib.sha256(packed.tobytes()).hexdigest())
