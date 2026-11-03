def tuple_minmax(xs)
  lo = 1_000_000
  hi = -1_000_000
  xs.each do |x|
    lo = x if x < lo
    hi = x if x > hi
  end
  [lo, hi]
end

def tuple_label(n)
  return "zero", 0 if n == 0
  return "many", n
end

def tuple_flags(n)
  [n, n.even?, :ok]
end

lo, hi = tuple_minmax([3, 9, 1, 4])
puts lo
puts hi

name, count = tuple_label(0)
puts name
puts count
pair = tuple_label(5)
puts pair[0]
puts pair[1]
puts pair[-1]
puts pair.first
puts pair.last
puts pair.size
puts pair.length

q, r = 17.divmod(5)
puts q
puts r
q, r = -7.divmod(2)
puts q
puts r
p 7.divmod(-2)

t = [1, "one"]
puts t[1]
p t
puts t.inspect
puts t.to_s
p [1, "a", :b, 2.5, true]
p [[1, "x"], [2, "y"]]

puts tuple_flags(4) == tuple_flags(4)
puts tuple_flags(4) == tuple_flags(3)
puts tuple_flags(4) != tuple_flags(5)
puts [1, "a"] == [1, "a"]
puts [1, "a"] == [1, "b"]
puts [[1, 2.5], "s"] == [[1, 2.5], "s"]

xs = t.to_a
puts xs.size
p xs

x = p 1, "two"
puts x[1]

labels = [[1, "a"], [2, "b"], [3, "c"]]
labels.each do |k, v|
  puts "#{k}=#{v}"
end
total = 0
labels.each_with_index do |pr, i|
  total += pr[0] * i
end
puts total

grid = {} #: Hash[[Integer, Integer], String]
grid[[0, 0]] = "origin"
grid[[1, 2]] = "east"
grid[[0, 0]] = "start"
puts grid[[0, 0]]
puts grid[[1, 2]]
puts grid[[2, 1]].nil?
puts grid.size
p grid

names = { [:a, "x"] => 1, [:a, "y"] => 2 } #: Hash[[Symbol, String], Integer]
puts names[[:a, "y"]]
puts names[[:a, "z"]].nil?

nested = {} #: Hash[[Integer, [String, bool]], Integer]
nested[[1, ["k", true]]] = 10
puts nested[[1, ["k", true]]]
puts nested[[1, ["k", false]]].nil?

pairs = [] #: Array[[Integer, String]]
5.times { |i| pairs << [i, "v#{i}"] }
puts pairs.size
p pairs[3]

puts [1, "a"]
puts [[2, :b], 3.5, true, [4, 5]]
