class DefProbe
  LIMIT = 3

  def pair(cycles:, flags: 0)
    cycles * 10 + flags
  end

  def run(cycles)
    flags = 2
    pair(cycles:) + pair(cycles:, flags:)
  end
end

p defined?(DefProbe)
p defined?(DefProbe::LIMIT)
p defined?(DefMissing)
p defined?(DefProbe::Nope)
p defined?(String)
puts(defined?(Integer) ? "core" : "none")
if defined?(DefMissing::Deeper)
  puts "present"
else
  puts "absent"
end
p DefProbe.new.run(4)
