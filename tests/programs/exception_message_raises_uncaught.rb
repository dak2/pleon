class EmBad < StandardError
  def message
    raise "oops"
  end
end
raise EmBad
