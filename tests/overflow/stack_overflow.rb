def so_deep(n)
  so_deep(n + 1) + 1
end

puts "start"
so_deep(0)
