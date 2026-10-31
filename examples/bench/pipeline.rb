# Array pipeline: `map`, `select`, `each` and a user iterator with `yield`.
def each_window(xs, size)
  i = 0
  while i + size <= xs.size
    yield xs.fetch(i), xs.fetch(i + size - 1)
    i += 1
  end
end

xs = [] #: Array[Integer]
300_000.times { |i| xs << (i * 7919) % 10_007 }

total = 0
20.times do
  squares = xs.map { |x| x * x }
  evens = squares.select { |x| x % 2 == 0 }
  evens.each { |x| total += x % 1000 }
  each_window(xs, 8) { |first, last| total += first < last ? 1 : 0 }
end
puts total
