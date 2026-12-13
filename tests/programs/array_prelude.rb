ints = [1, 0, 1, 5]
floats = [1.5, 2.5]
words = ["a", "b", "a"]
puts ints.count
puts ints.count(1)
puts words.count("a")
puts ints.count { |x| x == 1 }
puts floats.count { |x| x > 2.0 }
puts ints.sum
puts ints.sum { |x| x * 2 }
puts words.sum { |w| w.size }
puts ints.any? { |x| x > 4 }
puts ints.all? { |x| x > 0 }
puts ints.none? { |x| x > 9 }
p ints.find_index { |x| x == 5 }
p ints.find_index { |x| x == 7 }
OFFS = [-1, 0, 1]
def prelude_around(offsets, x)
  offsets.sum { |iy| offsets.count { |ix| ix + iy + x == 0 } }
end
puts prelude_around(OFFS, 0)
