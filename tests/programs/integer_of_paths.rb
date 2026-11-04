words = ["7", "x"]
big = 4611686018427387904
puts Integer("0x1f") + Integer(" -12 ")
puts Integer(words[0] || "1") + Integer(words[5] || 5)
puts Integer(words[5] || big) + 1
puts Integer(words[0] || big)
mixed = words[5] || big
puts Integer(mixed)
mixed = words[0] || big
puts Integer(mixed)
begin
  Integer("12abc")
rescue ArgumentError => e
  puts e.message
end
begin
  Integer(words[1] || 3)
rescue ArgumentError => e
  puts e.message
end
sum = 0
i = 0
while i < 5
  begin
    sum += Integer(words[i] || i)
  rescue ArgumentError
    sum += 100
  end
  i += 1
end
puts sum
puts ARGV.size
puts ARGV.size + ARGV.size
