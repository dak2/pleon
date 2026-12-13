h = { a: 1 }
puts h[:a] || 0
puts h[:b] || 0
words = ["x"]
puts words[0] || "none"
puts words[5] || "none"
mixed = words[5] || 3
puts mixed
puts Integer(words[5] || 12) + 1
puts Integer("  -0b101 ")
puts Integer("1_000") + Integer(7)
puts ARGV.size
puts ARGV[0] || "no args"
begin
  Integer("12abc")
rescue ArgumentError => e
  puts e.message
end
begin
  Integer(words[0] || 1)
rescue ArgumentError => e
  puts e.message
end
h2 = { a: 1 }
puts h2[:x] || h2[:y] || 10
puts h2[:x] || h2[:a] || 10
puts Integer(ARGV[0]) if ARGV.size > 0
