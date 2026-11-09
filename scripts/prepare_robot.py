"""Prepare the existing robot export for the native desktop viewer."""
from pathlib import Path
import json
import msgpack
import numpy as np

source = Path.home() / 'Reference/OffTopic/robot-simulator-2/assets/robot.msgpack'
model = msgpack.unpackb(source.read_bytes(), raw=False)
chunks = []
for body in model['bodies']:
    x, y, z, w = body['rotation']
    rotation = np.array([[1-2*(y*y+z*z), 2*(x*y-z*w), 2*(x*z+y*w)],
                         [2*(x*y+z*w), 1-2*(x*x+z*z), 2*(y*z-x*w)],
                         [2*(x*z-y*w), 2*(y*z+x*w), 1-2*(x*x+y*y)]])
    for visual in body['visuals']:
        verts = np.array(visual['vertices']) @ rotation.T + body['position']
        tri = verts[np.array(visual['triangles'])]
        normal = np.cross(tri[:, 1]-tri[:, 0], tri[:, 2]-tri[:, 0])
        normal /= np.maximum(np.linalg.norm(normal, axis=1, keepdims=True), 1e-12)
        values = np.empty((len(tri), 3, 9), dtype='<f4')
        values[:, :, :3] = tri
        values[:, :, 3:6] = normal[:, None, :]
        values[:, :, 6:] = visual['color']
        chunks.append(values.reshape(-1, 9))
vertices = np.concatenate(chunks)
low, high = vertices[:, :3].min(axis=0), vertices[:, :3].max(axis=0)
scale = 2 / max(high-low)
vertices[:, :3] = (vertices[:, :3] - (high+low)/2)*scale
out = Path('.local/robot');out.mkdir(parents=True, exist_ok=True)
vertices.tofile(out / 'vertices.bin')
meta = dict(source=str(source), count=len(vertices), triangles=len(vertices)//3,
            bodies=len(model['bodies']), joints=len(model['joints']),
            dimensions_mm=((high-low)*1000).tolist(), floor=float((low[2]-(high[2]+low[2])/2)*scale))
(out / 'model.json').write_text(json.dumps(meta))
print(meta)
