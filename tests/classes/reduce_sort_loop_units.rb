require_relative "require/reduce_sort_loop_lib"

xs = [4, 9, 1, 7]
p lib_total(xs), lib_sorted(xs), lib_count(5)
p xs.reduce(1) { |s, x| s * x }
p xs.sort! { |x, y| x <=> y }
i = 0
loop do
  i += 3
  break if i > 10
end
p i
