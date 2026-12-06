lut = [[1, 2], [3]]
t = [9000, lut, 4]
p t.uniq! { |e| e.object_id }
p t
p 3.object_id
p nil.object_id
p true.object_id
p false.object_id
p lut.object_id == lut.object_id
p lut.object_id == [[1, 2], [3]].object_id
