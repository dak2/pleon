a = (1..5).to_a
b = a.dup
b << 6
puts a.length
puts b.length
puts b.shift
puts b.shift
puts b.first
b << 7
puts b.length
i = 0
while i < 70000
  b << i
  b.shift
  i += 1
end
puts b.first
puts b.length
e = [1]
e.shift
puts e.shift.nil?
a.reverse!
puts a.first
puts a == [5, 4, 3, 2, 1]
puts a != [5, 4, 3, 2, 1]
puts a == [5, 4, 3]
puts [1.5, 2.0] == [1.5, 2.0]
puts ["x", "y"] == ["x", "y" + ""]
puts [[1], [2]] == [[1], [2]]
puts [1, nil] == [1, nil]
n = 0
while n < 3
  last = n
  n += 1
end
puts last
