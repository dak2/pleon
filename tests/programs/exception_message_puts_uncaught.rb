class EmLoud < StandardError
  def message
    puts "building message"
    "loud"
  end
end
raise EmLoud
