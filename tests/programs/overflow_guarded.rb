def og_count(i)
  while i <= 9223372036854775807
    i += 1
  end
  i
end

puts 1
puts og_count(9223372036854775806)
