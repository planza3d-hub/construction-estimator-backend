"""Turns words.json into words.bin: what the picture recognition compares a photo with.

Run again after changing words.json (needs numpy, onnxruntime and tokenizers):
  python tools/words.py text_model_quantized.onnx tokenizer.json
Both files come from https://huggingface.co/Xenova/clip-vit-base-patch16 (OpenAI CLIP, MIT).
words.bin holds one vector of 512 float32 (little endian, length 1) for every sentence, in the order of words.json.
"""
import json, pathlib, sys
import numpy as np, onnxruntime
from tokenizers import Tokenizer

here = pathlib.Path(__file__).parent.parent
model, tok = onnxruntime.InferenceSession(sys.argv[1]), Tokenizer.from_file(sys.argv[2])
words = json.loads((here / "words.json").read_text("utf8"))
out = []
for group in words.values():
    for sentences in group.values():
        for s in sentences:
            ids = tok.encode_batch([s])[0].ids
            v = model.run(None, {"input_ids": np.array([ids], np.int64)})[0][0]
            out.append(v / np.linalg.norm(v))
(here / "words.bin").write_bytes(np.array(out, "<f4").tobytes())
print(len(out), "sentences")
