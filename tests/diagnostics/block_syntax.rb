3.times { puts it }
3.times { |i; j| puts i }
3.times { |i = 1| puts i }
3.times(&:to_s)
