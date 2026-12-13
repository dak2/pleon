r = [1.5, 2.5].each { |x| break x if x > 2.0 }
puts r
s = 3.times { |i| break 1.5 if i == 1 }
puts s
t = Array.new(3) { |i| break 1.5 if i == 1; i * 1.0 }
puts t
