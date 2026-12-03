"""Rewrite the ddddocr captcha model into a small, standard-ONNX model.

Run once when the source model changes:

    python tools/slim_captcha_model.py models/sastrakit.onnx models/captcha-slim.onnx

What it does:
  1. Replaces the Microsoft-only `DynamicQuantizeLSTM` with a standard `LSTM`, and the integer
     convolutions/matmul (which re-quantize every activation) with float `Conv`/`MatMul`. The
     int8 weights stay int8 in the file and are dequantized by `Cast`/`Sub`/`Mul` nodes, which
     the runtime folds into constants at load time. Float math makes the result the same on
     every runtime.
  2. Trims the 8210-class output layer to the 63 classes the decoder reads (CTC blank + the
     alphanumeric charset). Class `i` of the new model is `KEEP[i]` of the old one.
  3. Drops dead nodes and the Microsoft opset imports.

The result runs on any standard ONNX runtime (sastrakit uses `tract`).
"""

import re
import sys
from pathlib import Path

import numpy as np
import onnx
from onnx import helper, numpy_helper as nh

CHARSET_RS = Path(__file__).resolve().parent.parent / "crates/captcha/src/charset.rs"


def charset_indices():
    """Old model class indices of the charset, in ascending order."""
    text = CHARSET_RS.read_text()
    return sorted(int(i) for i in re.findall(r"\((\d+),\s*'", text))


def main(src, dst):
    m = onnx.load(src)
    g = m.graph
    init = {t.name: t for t in g.initializer}

    def arr(name):
        return nh.to_array(init[name])

    def set_init(name, value):
        t = nh.from_array(value, name)
        if name in init:
            g.initializer.remove(init[name])
        g.initializer.append(t)
        init[name] = t

    # ── 1. DynamicQuantizeLSTM → LSTM ────────────────────────────────────────
    (lstm,) = [n for n in g.node if n.op_type == "DynamicQuantizeLSTM"]
    x, wq, rq, b = lstm.input[0], lstm.input[1], lstm.input[2], lstm.input[3]
    new_nodes = []
    lstm_inputs = [x]
    for q, kind in ((wq, "W"), (rq, "R")):
        base = q.removesuffix("_quantized")
        q_t = np.ascontiguousarray(arr(q).transpose(0, 2, 1))  # [dir, in, 4h] → [dir, 4h, in]
        scale = arr(f"{base}_scale").reshape(-1, 1, 1).astype(np.float32)
        zp = arr(f"{base}_zero_point").reshape(-1, 1, 1).astype(np.float32)
        set_init(f"lstm_{kind}_q", q_t)
        set_init(f"lstm_{kind}_scale", scale)
        set_init(f"lstm_{kind}_zp", zp)
        new_nodes += [
            helper.make_node("Cast", [f"lstm_{kind}_q"], [f"lstm_{kind}_f"], to=onnx.TensorProto.FLOAT),
            helper.make_node("Sub", [f"lstm_{kind}_f", f"lstm_{kind}_zp"], [f"lstm_{kind}_c"]),
            helper.make_node("Mul", [f"lstm_{kind}_c", f"lstm_{kind}_scale"], [f"lstm_{kind}"]),
        ]
        lstm_inputs.append(f"lstm_{kind}")
    lstm_inputs.append(b)  # initial_h / initial_c default to zeros, as the original passed.
    attrs = {a.name: helper.get_attribute_value(a) for a in lstm.attribute}
    std = helper.make_node(
        "LSTM",
        lstm_inputs,
        [lstm.output[0]],
        direction=attrs["direction"].decode(),
        hidden_size=attrs["hidden_size"],
        input_forget=attrs.get("input_forget", 0),
    )
    pos = list(g.node).index(lstm)
    g.node.remove(lstm)
    for i, n in enumerate(new_nodes + [std]):
        g.node.insert(pos + i, n)

    # ── 1b. Integer conv/matmul on dynamically quantized inputs → float ──────
    # The original quantizes every activation to uint8 before each ConvInteger/MatMulInteger.
    # Runtimes round that slightly differently, and the error compounds over 22 layers, so the
    # answer would depend on the runtime. Compute in float on the unquantized input instead,
    # with the int8 weights dequantized (minus zero point) at load time. The per-layer
    # `x_scale * w_scale` rescale that follows stays, with `x_scale` replaced by 1.
    producers = {o: n for n in g.node for o in n.output}
    set_init("one_f32", np.array(1.0, dtype=np.float32))
    for n in [n for n in g.node if n.op_type in ("ConvInteger", "MatMulInteger")]:
        dq = producers[n.input[0]]
        assert dq.op_type == "DynamicQuantizeLinear", dq.op_type
        x, (xq, x_scale, x_zp) = dq.input[0], dq.output
        w, w_zp = n.input[1], n.input[3]
        wf = f"{w}_f"
        new_nodes = [
            helper.make_node("Cast", [w], [f"{wf}_c"], to=onnx.TensorProto.FLOAT),
            helper.make_node("Cast", [w_zp], [f"{wf}_zp"], to=onnx.TensorProto.FLOAT),
            helper.make_node("Sub", [f"{wf}_c", f"{wf}_zp"], [wf]),
        ]
        if n.op_type == "ConvInteger":
            attrs = {a.name: helper.get_attribute_value(a) for a in n.attribute}
            new_nodes.append(helper.make_node("Conv", [x, wf], list(n.output), **attrs))
        else:
            new_nodes.append(helper.make_node("MatMul", [x, wf], list(n.output)))
        pos = list(g.node).index(n)
        g.node.remove(n)
        for i, nn in enumerate(new_nodes):
            g.node.insert(pos + i, nn)
        # Every remaining use of the dynamic scale is the rescale Mul: make it a no-op factor.
        for other in g.node:
            for i, name in enumerate(other.input):
                if name == x_scale:
                    other.input[i] = "one_f32"
                assert name != xq and name != x_zp, f"{other.op_type} still reads {name}"
        g.node.remove(dq)
    # Each conv adds its bias, rounded to the int32 grid of `x_scale * w_scale`, before the
    # rescale. With `x_scale` = 1 that is still well defined: keep the bias in float.
    consumers = {}
    for n in g.node:
        for name in n.input:
            consumers.setdefault(name, []).append(n)
    for n in g.node:
        if n.op_type == "Cast" and helper.get_attribute_value(n.attribute[0]) == onnx.TensorProto.INT32:
            (reshape,) = consumers[n.output[0]]
            assert reshape.op_type == "Reshape", reshape.op_type
            assert [c.op_type for c in consumers[reshape.output[0]]] == ["Add"]
            n.attribute[0].i = onnx.TensorProto.FLOAT

    # ── 2. Trim the output layer to the classes we decode ────────────────────
    keep = np.array([0] + charset_indices(), dtype=np.int64)
    (mm,) = [n for n in g.node if n.op_type == "MatMul"]
    head_w = mm.input[1].removesuffix("_f")  # the int8 initializer behind the dequantize
    set_init(head_w, np.ascontiguousarray(arr(head_w)[:, keep]))
    (bias_add,) = [n for n in g.node if n.op_type == "Add" and mm.output[0] in _upstream(g, n)]
    bias = next(i for i in bias_add.input if i in init)
    set_init(bias, arr(bias)[keep])
    # The final Reshape infers the class dimension (-1), so it follows the trimmed layer.

    # ── 3. Clean up ──────────────────────────────────────────────────────────
    _drop_dead(g)
    del m.opset_import[:]
    m.opset_import.append(helper.make_opsetid("", 12))
    del g.value_info[:]
    onnx.checker.check_model(m, full_check=True)
    onnx.save(m, dst)
    print(f"{dst}: {Path(dst).stat().st_size / 1e6:.2f} MB, {len(keep)} classes")
    print("KEEP =", keep.tolist())


def _upstream(g, node, depth=4):
    """Names produced up to `depth` nodes above `node`."""
    producers = {o: n for n in g.node for o in n.output}
    seen, frontier = set(), list(node.input)
    for _ in range(depth):
        nxt = []
        for name in frontier:
            seen.add(name)
            if name in producers:
                nxt += producers[name].input
        frontier = nxt
    return seen


def _drop_dead(g):
    live = {o.name for o in g.output}
    kept = []
    for n in reversed(list(g.node)):
        if any(o in live for o in n.output):
            kept.append(n)
            live.update(i for i in n.input if i)
    del g.node[:]
    g.node.extend(reversed(kept))
    for t in [t for t in g.initializer if t.name not in live]:
        g.initializer.remove(t)


if __name__ == "__main__":
    main(*sys.argv[1:3])
