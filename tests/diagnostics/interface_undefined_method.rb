class Scale
  def weight = 0
end

def weigh_text(w)
  "#{w.label}: #{w.weight}"
end

puts weigh_text(Scale.new)
