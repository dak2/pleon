total = 0
9223372036854775806.upto(9223372036854775807) do |i|
  total += 1
  puts i
end
puts total
5.upto(4) { |i| total += 100 }
puts total
puts "done"
