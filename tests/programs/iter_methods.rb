341.step(360, 8) { |x| puts x }
5.step(1, -2) { |x| puts x }
n = 0
0.step(248, 8) { |x| n += x }
puts n
r = 1.step(3, 1) { |x| x }
puts r
begin
  1.step(5, 0) { |x| puts x }
rescue ArgumentError => e
  puts e.message
end
big = 4611686018427387903
big.step(big + 2, 1) { |x| puts x }

p [3, 1, 2].sort
p [0.5, -1.5, 2.25].sort
p ["pear", "apple"].sort
p [0, 300, 255].sort[1]
fps = [59.9, 60.0, 58.5]
puts fps.sort[(fps.length * 0.05).floor]

p [[1, 2, 3], [4, 5, 6]].transpose
grid = [[0, 1], [2, 3], [4, 5]].transpose
p grid.size
begin
  [[1, 2], [3]].transpose
rescue IndexError => e
  puts e.message
end

s = [72, 105, 255, 289].pack("C*")
p s.bytes
p s.bytesize

defaults = {sprite_limit: 8, fps: 60, debug: 0}
opt = {fps: 30, frames: 100}
m = defaults.merge(opt)
p m
p defaults
p m.size

h = {fps: 60, debug: 0}
p h.merge(debug: 1, frames: fps.size)
p h

ints = [3, 2]
ints[3] = 1
begin
  p ints.sort
rescue ArgumentError => e
  puts e.class
end
strs = ["b", "a"]
strs[3] = "c"
begin
  p strs.sort
rescue ArgumentError => e
  puts e.class
end
floats = [1.5, 0.5]
floats[4] = 0.1
begin
  p floats.sort
rescue ArgumentError => e
  puts e.class
end
bigs = [4611686018427387904, 1]
bigs[3] = 2
begin
  p bigs.sort
rescue ArgumentError => e
  puts e.class
end
nan = 0.0 / 0.0
p [nan].sort.size
begin
  p [1.0, nan, 0.5].sort
rescue ArgumentError => e
  puts e.class
end
begin
  p [nan, nan].sort
rescue ArgumentError => e
  puts e.class
end
begin
  p [1.0, 2.0].sort_by { |x| x == 2.0 ? nan : x }
rescue ArgumentError => e
  puts e.class
end

max = 4611686018427387903
(max - 7).step(max, 3) { |x| puts x }
(max - 2).step(max + 4, 3) { |x| puts x }
min = -4611686018427387904
(min + 7).step(min, -3) { |x| puts x }
(min + 2).step(min - 4, -3) { |x| puts x }
5.step(4, 2) { |x| puts x }
4.step(5, -2) { |x| puts x }
down = -(fps.size - 1)
7.step(1, down) { |x| puts x }
(big + 4).step(big + 1, down) { |x| puts x }

ties = [1.0, 0.0, -0.0, -1.0, 0.0]
p ties.sort
p ties
mixed = [big + 2, -3, 7, -big - 2, big + 1, 7, -big - 2]
p mixed.sort
p mixed
p [5, -2, 5, 0, -9].sort
p ["b", "", "ab", "a"].sort
none = [] #: Array[Integer]
p none.sort

p [-1, -257, big + 5, -big - 1].pack("c*").bytes
bin = [200].pack("C*")
bin << "x"
p bin.bytes
p none.pack("C*").bytesize
holey = [1, 2]
holey[3] = 4
begin
  holey.pack("C*")
rescue TypeError => e
  puts e.message
end

gap = [[1]]
gap[0][2] = 5
p gap.transpose
p [[1.5], [2.0]].transpose
p [[true, false]].transpose
p [["a"], ["b"]].transpose
p [[[1], [2]], [[3], [4]]].transpose
hollow = [] #: Array[Array[Integer]]
p hollow.transpose
src = [[1, 2], [3, 4]]
flipped = src.transpose
flipped[0][0] = 99
p src, flipped
rows = [[1, 2]]
rows[2] = [3, 4]
begin
  rows.transpose
rescue TypeError => e
  puts e.message
end

names = {"a" => [1], "b" => [2]}
both = names.merge({"b" => [3], "c" => [4]})
both["d"] = [5]
p both
p names
empty = {} #: Hash[Integer, String]
p empty.merge(empty).size
wide = {}  #: Hash[Integer, Integer]
20.times { |i| wide[i] = i }
wide.delete(3)
more = wide.merge({100 => 1, 3 => 2})
p more.size, more.fetch(19), more.fetch(3), wide.key?(3), wide.size
p more.keys.sort == more.keys
p defaults.merge(sprite_limit: 1).keys
